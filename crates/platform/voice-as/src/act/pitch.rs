//! RMVPE: the pitch of a voice every 10 ms, in Hz, or 0 where there is none.
//! The picture part runs on the device, and the two rows of gates that read it
//! along the line run here, as each waits for the one before.
use anyhow::{Result, ensure};
use burn::tensor::{
    Tensor, TensorData,
    activation::relu,
    backend::Backend,
    module::{avg_pool2d, conv_transpose2d, conv2d},
    ops::{ConvOptions, ConvTransposeOptions},
};
use rustfft::{FftPlanner, num_complex::Complex32};

use crate::{layers::Source, numbers};

const LONG: usize = 1_024;
const HOP: usize = 160;
const MELS: usize = 128;
const DEEP: usize = 5;
const BLOCKS: usize = 4;
const INNER: usize = 4;
const GATES: usize = 256;
const STEPS: usize = 360;
/// Less sure than this is no pitch.
const SURE: f32 = 0.03;

struct Even<B: Backend> {
    mean: Tensor<B, 4>,
    by: Tensor<B, 4>,
    bias: Tensor<B, 4>,
}
impl<B: Backend> Even<B> {
    fn load(w: &impl Source<B>, p: &str, n: usize) -> Result<Self> {
        let get = |s: &str| {
            Ok::<_, anyhow::Error>(w.get(&format!("{p}.{s}"), [n])?.reshape([1, n, 1, 1]))
        };
        Ok(Self {
            mean: get("running_mean")?,
            by: get("weight")? / (get("running_var")? + 1e-5).sqrt(),
            bias: get("bias")?,
        })
    }
    fn apply(&self, x: Tensor<B, 4>) -> Tensor<B, 4> {
        (x - self.mean.clone()) * self.by.clone() + self.bias.clone()
    }
}

struct Block<B: Backend> {
    one: Tensor<B, 4>,
    one_even: Even<B>,
    two: Tensor<B, 4>,
    two_even: Even<B>,
    past: Option<(Tensor<B, 4>, Tensor<B, 1>)>,
}
fn plain(pad: usize) -> ConvOptions<2> {
    ConvOptions::new([1, 1], [pad, pad], [1, 1], 1)
}
impl<B: Backend> Block<B> {
    fn load(w: &impl Source<B>, p: &str, from: usize, to: usize) -> Result<Self> {
        let past = format!("{p}.shortcut");
        Ok(Self {
            one: w.get(&format!("{p}.conv.0.weight"), [to, from, 3, 3])?,
            one_even: Even::load(w, &format!("{p}.conv.1"), to)?,
            two: w.get(&format!("{p}.conv.3.weight"), [to, to, 3, 3])?,
            two_even: Even::load(w, &format!("{p}.conv.4"), to)?,
            past: if from == to {
                None
            } else {
                Some((
                    w.get(&format!("{past}.weight"), [to, from, 1, 1])?,
                    w.get(&format!("{past}.bias"), [to])?,
                ))
            },
        })
    }
    fn apply(&self, x: Tensor<B, 4>) -> Tensor<B, 4> {
        let y = conv2d(x.clone(), self.one.clone(), None, plain(1));
        let y = conv2d(
            relu(self.one_even.apply(y)),
            self.two.clone(),
            None,
            plain(1),
        );
        let y = relu(self.two_even.apply(y));
        match &self.past {
            Some((w, bias)) => y + conv2d(x, w.clone(), Some(bias.clone()), plain(0)),
            None => y + x,
        }
    }
}

fn blocks<B: Backend>(
    w: &impl Source<B>,
    p: &str,
    from: usize,
    to: usize,
) -> Result<Vec<Block<B>>> {
    (0..BLOCKS)
        .map(|i| Block::load(w, &format!("{p}.{i}"), if i == 0 { from } else { to }, to))
        .collect()
}
fn through<B: Backend>(all: &[Block<B>], x: Tensor<B, 4>) -> Tensor<B, 4> {
    all.iter().fold(x, |x, b| b.apply(x))
}

/// Weights as rows, for what runs here: `[out][in]`.
struct Table {
    w: Vec<f32>,
    wide: usize,
}
impl Table {
    fn load<B: Backend>(w: &impl Source<B>, key: &str, out: usize, wide: usize) -> Result<Self> {
        Ok(Self {
            w: numbers(w.get(key, [out, wide])?)?,
            wide,
        })
    }
    /// Adds each row times `x` to `to`.
    fn add(&self, x: &[f32], to: &mut [f32]) {
        for (row, o) in self.w.chunks_exact(self.wide).zip(to) {
            // Eight sums side by side, which the compiler makes one of.
            let mut sums = [0.0_f32; 8];
            for (a, b) in row.chunks_exact(8).zip(x.chunks_exact(8)) {
                (0..8).for_each(|i| sums[i] += a[i] * b[i]);
            }
            *o += sums.iter().sum::<f32>();
        }
    }
}

/// One direction of PyTorch's GRU.
struct Gates {
    into: Table,
    from: Table,
    bias: Vec<f32>,
    bias_from: Vec<f32>,
}
impl Gates {
    fn load<B: Backend>(w: &impl Source<B>, side: &str) -> Result<Self> {
        let name = |s: &str| format!("pitch.fc.0.gru.{s}_l0{side}");
        Ok(Self {
            into: Table::load(w, &name("weight_ih"), 3 * GATES, 3 * MELS)?,
            from: Table::load(w, &name("weight_hh"), 3 * GATES, GATES)?,
            bias: numbers(w.get(&name("bias_ih"), [3 * GATES])?)?,
            bias_from: numbers(w.get(&name("bias_hh"), [3 * GATES])?)?,
        })
    }
    fn step(&self, x: &[f32], h: &mut [f32; GATES]) {
        let mut a = self.bias.clone();
        self.into.add(x, &mut a);
        let mut b = self.bias_from.clone();
        self.from.add(h, &mut b);
        let near = |x: f32| 1. / (1. + (-x).exp());
        for i in 0..GATES {
            let reset = near(a[i] + b[i]);
            let keep = near(a[GATES + i] + b[GATES + i]);
            let new = (a[2 * GATES + i] + reset * b[2 * GATES + i]).tanh();
            h[i] = (1. - keep) * new + keep * h[i];
        }
    }
}

pub(crate) struct Pitch<B: Backend> {
    even: Even<B>,
    down: Vec<Vec<Block<B>>>,
    inner: Vec<Vec<Block<B>>>,
    up: Vec<(Tensor<B, 4>, Even<B>, Vec<Block<B>>)>,
    last: (Tensor<B, 4>, Tensor<B, 1>),
    ahead: Gates,
    back: Gates,
    out: Table,
    out_bias: Vec<f32>,
}

impl<B: Backend> Pitch<B> {
    pub fn load(w: &impl Source<B>) -> Result<Self> {
        let down = (0..DEEP).map(|i| {
            let from = if i == 0 { 1 } else { 8 << i };
            blocks(
                w,
                &format!("pitch.unet.encoder.layers.{i}.conv"),
                from,
                16 << i,
            )
        });
        let inner = (0..INNER).map(|i| {
            let from = if i == 0 { 256 } else { 512 };
            blocks(
                w,
                &format!("pitch.unet.intermediate.layers.{i}.conv"),
                from,
                512,
            )
        });
        let up = (0..DEEP).map(|i| {
            let (from, to) = (512 >> i, 256 >> i);
            let p = format!("pitch.unet.decoder.layers.{i}");
            Ok((
                w.get(&format!("{p}.conv1.0.weight"), [from, to, 3, 3])?,
                Even::load(w, &format!("{p}.conv1.1"), to)?,
                blocks(w, &format!("{p}.conv2"), 2 * to, to)?,
            ))
        });
        Ok(Self {
            even: Even::load(w, "pitch.unet.encoder.bn", 1)?,
            down: down.collect::<Result<_>>()?,
            inner: inner.collect::<Result<_>>()?,
            up: up.collect::<Result<_>>()?,
            last: (
                w.get("pitch.cnn.weight", [3, 16, 3, 3])?,
                w.get("pitch.cnn.bias", [3])?,
            ),
            ahead: Gates::load(w, "")?,
            back: Gates::load(w, "_reverse")?,
            out: Table::load(w, "pitch.fc.1.weight", STEPS, 2 * GATES)?,
            out_bias: numbers(w.get("pitch.fc.1.bias", [STEPS])?)?,
        })
    }

    /// The pitch at each 10 ms of 16 kHz samples, one more than they fill.
    pub fn apply(&self, samples: &[f32], device: &B::Device) -> Result<Vec<f32>> {
        ensure!(samples.len() > LONG, "too short to have a pitch");
        let mut mel = mel(samples);
        let frames = mel.len() / MELS;
        // The halvings ask for a multiple of 32.
        let whole = frames.next_multiple_of(32);
        mel.resize(whole * MELS, 0.);
        let x = Tensor::<B, 4>::from_data(TensorData::new(mel, [1, 1, whole, MELS]), device);
        let mut x = self.even.apply(x);
        let mut kept = Vec::new();
        for part in &self.down {
            let y = through(part, x);
            x = avg_pool2d(y.clone(), [2, 2], [2, 2], [0, 0], true, false);
            kept.push(y);
        }
        for part in &self.inner {
            x = through(part, x);
        }
        for (w, even, part) in &self.up {
            let how = ConvTransposeOptions::new([2, 2], [1, 1], [1, 1], [1, 1], 1);
            let y = relu(even.apply(conv_transpose2d(x, w.clone(), None, how)));
            let past = kept.pop().expect("one for each halving");
            x = through(part, Tensor::cat(vec![y, past], 1));
        }
        let x = conv2d(x, self.last.0.clone(), Some(self.last.1.clone()), plain(1));
        // Three pictures side by side for each moment.
        let rows = numbers(x.swap_dims(1, 2).reshape([whole, 3 * MELS]))?;
        let rows: Vec<&[f32]> = rows.chunks_exact(3 * MELS).collect();
        let mut both = vec![0.0_f32; whole * 2 * GATES];
        let mut h = [0.0_f32; GATES];
        for (i, row) in rows.iter().enumerate() {
            self.ahead.step(row, &mut h);
            both[i * 2 * GATES..][..GATES].copy_from_slice(&h);
        }
        h = [0.0; GATES];
        for (i, row) in rows.iter().enumerate().rev() {
            self.back.step(row, &mut h);
            both[i * 2 * GATES + GATES..][..GATES].copy_from_slice(&h);
        }
        let hz = both.chunks_exact(2 * GATES).take(frames).map(|row| {
            let mut out = self.out_bias.clone();
            self.out.add(row, &mut out);
            out.iter_mut().for_each(|x| *x = 1. / (1. + (-*x).exp()));
            heard(&out)
        });
        Ok(hz.collect())
    }
}

/// The pitch in Hz of how sure each of 360 steps of 20 cents is.
fn heard(sure: &[f32]) -> f32 {
    let top = (0..sure.len())
        .max_by(|a, b| sure[*a].total_cmp(&sure[*b]))
        .unwrap_or(0);
    if sure.get(top).is_none_or(|s| *s <= SURE) {
        return 0.;
    }
    let (mut sum, mut all) = (0.0_f64, 0.0_f64);
    let near = top.saturating_sub(4)..(top + 5).min(sure.len());
    for i in near {
        let cents = 20. * i as f64 + 1_997.379_408_437_619_1;
        sum += f64::from(sure[i]) * cents;
        all += f64::from(sure[i]);
    }
    (10. * (sum / all / 1_200.).exp2()) as f32
}

/// The mirrored place of sample `i` in `n` of them, as far out as it may be.
pub(crate) fn mirrored(i: isize, n: usize) -> usize {
    if n < 2 {
        return 0;
    }
    let turn = 2 * (n as isize - 1);
    let i = i.rem_euclid(turn);
    i.min(turn - i) as usize
}

/// Rows of 128 logs of mels from 30 Hz to 8 kHz, every 10 ms.
fn mel(samples: &[f32]) -> Vec<f32> {
    let bank = super::spectrum::bank(
        16_000.,
        LONG,
        MELS,
        30.,
        8_000.,
        super::spectrum::Scale::Htk,
    );
    let window = super::spectrum::hann(LONG);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(LONG);
    let mut out = Vec::new();
    for t in 0..=samples.len() / HOP {
        let from = (t * HOP) as isize - (LONG / 2) as isize;
        let mut all: Vec<Complex32> = (0..LONG)
            .map(|i| {
                Complex32::new(
                    samples[mirrored(from + i as isize, samples.len())] * window[i],
                    0.,
                )
            })
            .collect();
        fft.process(&mut all);
        let size: Vec<f32> = all[..=LONG / 2].iter().map(|c| c.norm()).collect();
        for row in bank.chunks_exact(LONG / 2 + 1) {
            let sum: f32 = row.iter().zip(&size).map(|(w, s)| w * s).sum();
            out.push(sum.max(1e-5).ln());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_surest_step_and_its_neighbours_give_the_pitch() {
        let mut sure = vec![0.0; STEPS];
        assert_eq!(heard(&sure), 0.);
        // Cents are counted from 10 Hz: 220 Hz is 5351.3.
        let at = (5_351.318 - 1_997.379_4) / 20.0_f64;
        let low = at.floor();
        sure[low as usize] = (1. - (at - low)) as f32;
        sure[low as usize + 1] = (at - low) as f32;
        assert!((heard(&sure) - 220.).abs() < 0.01, "{}", heard(&sure));
    }

    #[test]
    fn a_mirror_turns_at_both_ends() {
        let got: Vec<usize> = (-3..7).map(|i| mirrored(i, 4)).collect();
        assert_eq!(got, [3, 2, 1, 0, 1, 2, 3, 2, 1, 0]);
    }

    #[test]
    fn a_gate_that_keeps_everything_changes_nothing() {
        let zero = |out: usize, wide: usize| Table {
            w: vec![0.; out * wide],
            wide,
        };
        let mut bias = vec![0.0; 3 * GATES];
        bias[GATES..2 * GATES].fill(50.);
        let g = Gates {
            into: zero(3 * GATES, 3 * MELS),
            from: zero(3 * GATES, GATES),
            bias,
            bias_from: vec![0.; 3 * GATES],
        };
        let mut h = [0.25; GATES];
        g.step(&[1.; 3 * MELS], &mut h);
        assert!(h.iter().all(|x| (x - 0.25).abs() < 1e-6));
    }
}
