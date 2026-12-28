//! How much a line sounds like a speaker to a network that was made to tell
//! speakers apart: WeSpeaker's ResNet34-LM, taught on VoxCeleb (README.md,
//! "Whose voice it is"). It ranks takes. It does not tell that one is good.
use crate::layers::Weights;
use anyhow::{Context, Result, ensure};
use burn::tensor::{
    Tensor, TensorData, activation::relu, backend::Backend, module, ops::ConvOptions,
};
use rustfft::{FftPlanner, num_complex::Complex32};
use safetensors::SafeTensors;
use std::{fs, path::Path};

const MELS: usize = 80;
/// Values of a voice print.
pub const PRINT: usize = 256;

/// 24 kHz to 16 kHz: a windowed sinc that ends at 7.6 kHz.
fn to_16k(x: &[f32]) -> Vec<f32> {
    const HALF: isize = 48;
    let cut = 7_600. / 24_000.;
    (0..x.len() * 2 / 3)
        .map(|n| {
            let at = n as f64 * 1.5;
            let mid = at.floor() as isize;
            let (mut sum, mut all) = (0.0_f64, 0.0_f64);
            for i in mid - HALF + 1..=mid + HALF {
                let d = i as f64 - at;
                let turn = std::f64::consts::PI * 2. * cut * d;
                let sinc = if d == 0. { 1. } else { turn.sin() / turn };
                let hann = 0.5 + 0.5 * (std::f64::consts::PI * d / (HALF as f64 + 1.)).cos();
                let w = sinc * hann;
                all += w;
                if let Some(v) = usize::try_from(i).ok().and_then(|i| x.get(i)) {
                    sum += w * f64::from(*v);
                }
            }
            (sum / all) as f32
        })
        .collect()
}

/// Kaldi's log mel filter bank as WeSpeaker is fed it: 25 ms every 10 ms at
/// 16 kHz, no dither, a Hamming window, 80 bands from 20 Hz, and the mean of
/// each band taken off. Rows of 80 a frame.
fn bank(x: &[f32]) -> Vec<f32> {
    const WIN: usize = 400;
    const HOP: usize = 160;
    const N: usize = 512;
    let mel = |f: f64| 1127. * (1. + f / 700.).ln();
    let (low, high) = (mel(20.), mel(8_000.));
    let step = (high - low) / (MELS + 1) as f64;
    let weights: Vec<Vec<(usize, f32)>> = (0..MELS)
        .map(|m| {
            let left = low + m as f64 * step;
            (0..N / 2)
                .filter_map(|i| {
                    let at = (mel(i as f64 * 16_000. / N as f64) - left) / step;
                    let w = if at <= 1. { at } else { 2. - at };
                    (w > 0.).then_some((i, w as f32))
                })
                .collect()
        })
        .collect();
    let window: Vec<f32> = (0..WIN)
        .map(|i| {
            let turn = std::f64::consts::TAU * i as f64 / (WIN - 1) as f64;
            (0.54 - 0.46 * turn.cos()) as f32
        })
        .collect();
    let fft = FftPlanner::<f32>::new().plan_fft_forward(N);
    let mut buf = vec![Complex32::default(); N];
    let mut out = Vec::new();
    for frame in x.windows(WIN).step_by(HOP) {
        let mean = frame.iter().sum::<f32>() / WIN as f32;
        let at = |i: usize| (frame[i] - mean) * 32_768.;
        for (i, b) in buf.iter_mut().enumerate() {
            *b = Complex32::default();
            if i < WIN {
                b.re = (at(i) - 0.97 * at(i.saturating_sub(1))) * window[i];
            }
        }
        fft.process(&mut buf);
        for band in &weights {
            let e: f32 = band.iter().map(|(i, w)| buf[*i].norm_sqr() * w).sum();
            out.push(e.max(f32::EPSILON).ln());
        }
    }
    let frames = out.len() / MELS;
    for m in 0..MELS {
        let mean = out.iter().skip(m).step_by(MELS).sum::<f32>() / frames.max(1) as f32;
        out.iter_mut()
            .skip(m)
            .step_by(MELS)
            .for_each(|v| *v -= mean);
    }
    out
}

struct Conv<B: Backend> {
    w: Tensor<B, 4>,
    bias: Tensor<B, 1>,
    stride: usize,
}
impl<B: Backend> Conv<B> {
    /// Kernels are kept [out, bands, frames, in], with batch norm folded in.
    fn load(w: &Weights<B>, p: &str, io: [usize; 2], k: usize, stride: usize) -> Result<Self> {
        Ok(Self {
            w: w.get(&format!("{p}.weight"), [io[1], k, k, io[0]])?
                .permute([0, 3, 1, 2]),
            bias: w.get(&format!("{p}.bias"), [io[1]])?,
            stride,
        })
    }
    fn apply(&self, x: Tensor<B, 4>) -> Tensor<B, 4> {
        let (s, pad) = (self.stride, self.w.dims()[2] / 2);
        module::conv2d(
            x,
            self.w.clone(),
            Some(self.bias.clone()),
            ConvOptions::new([s, s], [pad, pad], [1, 1], 1),
        )
    }
}

struct Block<B: Backend> {
    one: Conv<B>,
    two: Conv<B>,
    short: Option<Conv<B>>,
}

/// The network, which gives a print of whoever speaks.
pub struct Listener<B: Backend> {
    first: Conv<B>,
    blocks: Vec<Block<B>>,
    out: Tensor<B, 2>,
    bias: Tensor<B, 2>,
    device: B::Device,
}

impl<B: Backend> Listener<B> {
    /// `file` is `model.safetensors` of `aufklarer/WeSpeaker-ResNet34-LM-MLX`.
    pub fn load(file: &Path, device: B::Device) -> Result<Self> {
        let bytes = fs::read(file).with_context(|| format!("loading {}", file.display()))?;
        let w = Weights::<B> {
            file: SafeTensors::deserialize(&bytes)?,
            device: &device,
        };
        let mut blocks = Vec::new();
        let mut from = 32;
        for (layer, (count, to)) in [(3, 32), (4, 64), (6, 128), (3, 256)].iter().enumerate() {
            for i in 0..*count {
                let p = format!("layer{}.{i}", layer + 1);
                let stride = if i == 0 && layer > 0 { 2 } else { 1 };
                blocks.push(Block {
                    one: Conv::load(&w, &format!("{p}.conv1"), [from, *to], 3, stride)?,
                    two: Conv::load(&w, &format!("{p}.conv2"), [*to, *to], 3, 1)?,
                    short: (stride == 2)
                        .then(|| Conv::load(&w, &format!("{p}.shortcut"), [from, *to], 1, 2))
                        .transpose()?,
                });
                from = *to;
            }
        }
        let first = Conv::load(&w, "conv1", [1, 32], 3, 1)?;
        let out = w.get("embedding.weight", [PRINT, 5_120])?.transpose();
        let bias = w.get("embedding.bias", [PRINT])?.reshape([1, PRINT]);
        Ok(Self {
            first,
            blocks,
            out,
            bias,
            device,
        })
    }

    /// The print of whoever speaks in 24 kHz samples, of length one.
    pub fn print(&self, samples: &[f32]) -> Result<Vec<f32>> {
        let rows = bank(&to_16k(samples));
        let frames = rows.len() / MELS;
        ensure!(frames >= 32, "too short to tell a voice by");
        let x = Tensor::<B, 3>::from_data(TensorData::new(rows, [1, frames, MELS]), &self.device);
        let mut h = relu(self.first.apply(x.swap_dims(1, 2).unsqueeze_dim::<4>(1)));
        for b in &self.blocks {
            let y = b.two.apply(relu(b.one.apply(h.clone())));
            h = relu(match &b.short {
                Some(short) => y + short.apply(h),
                None => y + h,
            });
        }
        let [_, c, f, t] = h.dims();
        let h = h.reshape([c * f, t]);
        let mean = h.clone().mean_dim(1);
        let off = h - mean.clone();
        let spread = ((off.clone() * off).sum_dim(1) / (t - 1) as f32 + 1e-7).sqrt();
        let pooled = Tensor::cat(vec![mean, spread], 0).transpose();
        let print = (pooled.matmul(self.out.clone()) + self.bias.clone())
            .into_data()
            .convert::<f32>()
            .into_vec::<f32>()
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        ensure!(print.iter().all(|v| v.is_finite()), "non-finite print");
        Ok(unit(print))
    }
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let long = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
    v.iter_mut().for_each(|x| *x /= long);
    v
}

/// The cosine of two prints: 1 is the same.
pub fn alike(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The print half way between others.
pub fn middle(prints: &[Vec<f32>]) -> Vec<f32> {
    let mut sum = vec![0.; PRINT];
    for p in prints {
        sum.iter_mut().zip(p).for_each(|(s, x)| *s += x);
    }
    unit(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, rate: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / rate).sin())
            .collect()
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_level_and_one_too_high_goes() {
        let got = to_16k(&sine(1_000., 24_000., 6_000));
        let want = sine(1_000., 16_000., 4_000);
        assert_eq!(got.len(), 4_000);
        for i in 100..3_900 {
            assert!(
                (got[i] - want[i]).abs() < 2e-3,
                "{i}: {} {}",
                got[i],
                want[i]
            );
        }
        let gone = to_16k(&sine(9_500., 24_000., 6_000));
        assert!(gone[100..3_900].iter().all(|v| v.abs() < 5e-3));
    }

    #[test]
    fn a_tone_is_loudest_in_its_own_band() {
        let mut x = sine(1_000., 16_000., 8_000);
        x.extend(vec![0.; 8_000]);
        let rows = bank(&x);
        assert_eq!(rows.len(), 98 * MELS);
        let row = &rows[20 * MELS..21 * MELS];
        let top = (0..MELS)
            .max_by(|a, b| row[*a].total_cmp(&row[*b]))
            .unwrap();
        // Band m is centred (m + 1) steps up from 20 Hz.
        let mel = |f: f32| 1127. * (1. + f / 700.).ln();
        let step = (mel(8_000.) - mel(20.)) / 81.;
        let centre = mel(20.) + (top + 1) as f32 * step;
        assert!((centre - mel(1_000.)).abs() <= step, "band {top}");
    }

    #[test]
    fn prints_are_compared_by_their_direction() {
        let a = unit(vec![3., 0., 4.]);
        assert!((alike(&a, &a) - 1.).abs() < 1e-6);
        assert!(alike(&a, &unit(vec![-4., 0., 3.])).abs() < 1e-6);
    }
}
