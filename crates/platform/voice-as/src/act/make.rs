//! RVC's voice: a VITS whose words come from ContentVec and whose tune comes
//! as a sine. `words` guesses what each moment is like from what is said,
//! `real` tells it from a recording, `turn` goes between the two, and `sound`
//! makes 32 kHz samples of it.
use std::ops::Range;

use anyhow::Result;
use burn::tensor::{
    Int, Tensor, TensorData,
    activation::{leaky_relu, relu, sigmoid, softmax, tanh},
    backend::Backend,
    module::conv_transpose1d,
    ops::{ConvOptions, ConvTransposeOptions},
};

use super::{HOP, RATE, content, spectrum::SIZES};
use crate::layers::{Conv, Dense, Norm, Source, same};

/// Values that tell of a moment of 10 ms.
pub(crate) const WIDE: usize = 192;
const HEADS: usize = 2;
const EACH: usize = WIDE / HEADS;
/// How far apart two moments are still told apart by it.
const FAR: usize = 10;
const WHO: usize = 256;
/// The people the base was taught on. Hers takes the place of the first, and
/// she as an old disc holds her, with no top, of the second.
pub(crate) const PEOPLE: usize = 109;
const STEPS: [(usize, usize); 4] = [(10, 20), (8, 16), (2, 4), (2, 4)];
const KERNELS: [usize; 3] = [3, 7, 11];
const FULL: usize = 512;

/// `[1, 1, n, n]` places by how far apart two moments are, and
/// `[1, 1, n, 21]` moments by how far they are from each.
struct Far<B: Backend> {
    apart: Tensor<B, 4, Int>,
    beside: Tensor<B, 4, Int>,
}
impl<B: Backend> Far<B> {
    fn new(b: usize, n: usize, device: &B::Device) -> Self {
        let ints = |v: Vec<i32>, wide: usize| {
            Tensor::<B, 4, Int>::from_data(TensorData::new(v, [1, 1, n, wide]), device)
                .repeat_dim(0, b)
                .repeat_dim(1, HEADS)
        };
        Self {
            apart: ints(apart(n), n),
            beside: ints(beside(n), 2 * FAR + 1),
        }
    }
}
/// For each pair of moments, which of the 21 distances it is, or 21 for
/// further.
fn apart(n: usize) -> Vec<i32> {
    let one = |i: usize, j: usize| match (j + FAR).checked_sub(i) {
        Some(d) if d <= 2 * FAR => d as i32,
        _ => 2 * FAR as i32 + 1,
    };
    (0..n)
        .flat_map(|i| (0..n).map(move |j| one(i, j)))
        .collect()
}
/// For each moment, the one at each of the 21 distances, or `n` for none.
fn beside(n: usize) -> Vec<i32> {
    let one = |i: usize, d: usize| match (i + d).checked_sub(FAR) {
        Some(j) if j < n => j as i32,
        _ => n as i32,
    };
    (0..n)
        .flat_map(|i| (0..=2 * FAR).map(move |d| one(i, d)))
        .collect()
}

struct Attend<B: Backend> {
    q: Conv<B>,
    k: Conv<B>,
    v: Conv<B>,
    out: Conv<B>,
    near_k: Tensor<B, 4>,
    near_v: Tensor<B, 4>,
}
impl<B: Backend> Attend<B> {
    fn load(w: &impl Source<B>, p: &str) -> Result<Self> {
        let conv = |s: &str| w.conv(&format!("{p}.conv_{s}"), [WIDE, WIDE, 1], same(1, 1));
        let near = |s: &str| w.get(&format!("{p}.emb_rel_{s}"), [1, 1, 2 * FAR + 1, EACH]);
        // The published shape leaves out the first side.
        Ok(Self {
            q: conv("q")?,
            k: conv("k")?,
            v: conv("v")?,
            out: conv("o")?,
            near_k: near("k")?,
            near_v: near("v")?,
        })
    }
    fn apply(&self, x: &Tensor<B, 3>, far: &Far<B>) -> Tensor<B, 3> {
        let [b, _, n] = x.dims();
        let heads = |t: Tensor<B, 3>| t.reshape([b, HEADS, EACH, n]).swap_dims(2, 3);
        let q = heads(self.q.apply(x.clone())) / (EACH as f32).sqrt();
        let k = heads(self.k.apply(x.clone()));
        let v = heads(self.v.apply(x.clone()));
        let none = Tensor::<B, 4>::zeros([b, HEADS, n, 1], &x.device());
        let wide = |t: &Tensor<B, 4>| t.clone().repeat_dim(0, b).repeat_dim(1, HEADS);
        let near = q.clone().matmul(wide(&self.near_k).transpose());
        let near = Tensor::cat(vec![near, none.clone()], 3).gather(3, far.apart.clone());
        let p = softmax(q.matmul(k.transpose()) + near, 3);
        let beside = Tensor::cat(vec![p.clone(), none], 3).gather(3, far.beside.clone());
        let y = p.matmul(v) + beside.matmul(wide(&self.near_v));
        self.out.apply(y.swap_dims(2, 3).reshape([b, WIDE, n]))
    }
}

struct Words<B: Backend> {
    said: Dense<B>,
    tune: Tensor<B, 2>,
    layers: Vec<(Attend<B>, Norm<B>, [Conv<B>; 2], Norm<B>)>,
    out: Conv<B>,
}
impl<B: Backend> Words<B> {
    fn load(w: &impl Source<B>) -> Result<Self> {
        let layers = (0..6).map(|i| {
            let p = "enc_p.encoder";
            let norm = |j: usize| {
                let p = format!("{p}.norm_layers_{j}.{i}");
                w.norm_of(&format!("{p}.gamma"), &format!("{p}.beta"), WIDE)
            };
            let f = format!("{p}.ffn_layers.{i}");
            Ok((
                Attend::load(w, &format!("{p}.attn_layers.{i}"))?,
                norm(1)?,
                [
                    w.conv(&format!("{f}.conv_1"), [768, WIDE, 3], same(3, 1))?,
                    w.conv(&format!("{f}.conv_2"), [WIDE, 768, 3], same(3, 1))?,
                ],
                norm(2)?,
            ))
        });
        Ok(Self {
            said: w.dense("enc_p.emb_phone", content::WIDE, WIDE)?,
            tune: w.get("enc_p.emb_pitch.weight", [256, WIDE])?,
            layers: layers.collect::<Result<_>>()?,
            out: w.conv("enc_p.proj", [2 * WIDE, WIDE, 1], same(1, 1))?,
        })
    }
    /// `said` is `[batch, frames, 768]` and `tune` a step for each frame.
    fn apply(&self, said: Tensor<B, 3>, tune: Tensor<B, 1, Int>) -> [Tensor<B, 3>; 2] {
        let [b, n, _] = said.dims();
        let far = Far::new(b, n, &said.device());
        let tune = self.tune.clone().select(0, tune).reshape([b, n, WIDE]);
        let x = (self.said.apply(said) + tune) * (WIDE as f32).sqrt();
        let mut x = leaky_relu(x, 0.1).swap_dims(1, 2);
        for (attend, one, [up, down], two) in &self.layers {
            x = one.across(x.clone() + attend.apply(&x, &far));
            x = two.across(x.clone() + down.apply(relu(up.apply(x))));
        }
        halves(self.out.apply(x))
    }
}
fn halves<B: Backend>(x: Tensor<B, 3>) -> [Tensor<B, 3>; 2] {
    let half = x.dims()[1] / 2;
    [x.clone().narrow(1, 0, half), x.narrow(1, half, half)]
}

/// WaveNet's gated layers, each told who speaks.
struct Gated<B: Backend> {
    who: Conv<B>,
    layers: Vec<[Conv<B>; 2]>,
}
impl<B: Backend> Gated<B> {
    fn load(w: &impl Source<B>, p: &str, count: usize) -> Result<Self> {
        let layers = (0..count).map(|i| {
            let out = if i + 1 < count { 2 * WIDE } else { WIDE };
            Ok([
                w.conv(
                    &format!("{p}.in_layers.{i}"),
                    [2 * WIDE, WIDE, 5],
                    same(5, 1),
                )?,
                w.conv(
                    &format!("{p}.res_skip_layers.{i}"),
                    [out, WIDE, 1],
                    same(1, 1),
                )?,
            ])
        });
        Ok(Self {
            who: w.conv(
                &format!("{p}.cond_layer"),
                [2 * WIDE * count, WHO, 1],
                same(1, 1),
            )?,
            layers: layers.collect::<Result<_>>()?,
        })
    }
    fn apply(&self, mut x: Tensor<B, 3>, who: &Tensor<B, 3>) -> Tensor<B, 3> {
        let who = self.who.apply(who.clone());
        let mut sum = x.zeros_like();
        for (i, [into, out]) in self.layers.iter().enumerate() {
            let y = into.apply(x.clone()) + who.clone().narrow(1, i * 2 * WIDE, 2 * WIDE);
            let [a, b] = halves(y);
            let y = out.apply(tanh(a) * sigmoid(b));
            if i + 1 < self.layers.len() {
                let [on, skip] = halves(y);
                x = x + on;
                sum = sum + skip;
            } else {
                sum = sum + y;
            }
        }
        sum
    }
}

/// Gated layers between two plain ones.
struct Turn<B: Backend> {
    into: Conv<B>,
    gated: Gated<B>,
    out: Conv<B>,
}
impl<B: Backend> Turn<B> {
    fn load(
        w: &impl Source<B>,
        p: &str,
        (from, to): (usize, usize),
        count: usize,
        last: &str,
    ) -> Result<Self> {
        Ok(Self {
            into: w.conv(&format!("{p}.pre"), [WIDE, from, 1], same(1, 1))?,
            gated: Gated::load(w, &format!("{p}.enc"), count)?,
            out: w.conv(&format!("{p}.{last}"), [to, WIDE, 1], same(1, 1))?,
        })
    }
    fn apply(&self, x: Tensor<B, 3>, who: &Tensor<B, 3>) -> Tensor<B, 3> {
        self.out.apply(self.gated.apply(self.into.apply(x), who))
    }
}

struct Longer<B: Backend> {
    w: Tensor<B, 3>,
    bias: Tensor<B, 1>,
    how: ConvTransposeOptions<1>,
    tune: Conv<B>,
    parts: Vec<Vec<[Conv<B>; 2]>>,
}
struct Sound<B: Backend> {
    tune: [Tensor<B, 1>; 2],
    before: Conv<B>,
    who: Conv<B>,
    steps: Vec<Longer<B>>,
    after: Conv<B>,
}
impl<B: Backend> Sound<B> {
    fn load(w: &impl Source<B>) -> Result<Self> {
        let mut steps = Vec::new();
        for (i, (by, k)) in STEPS.into_iter().enumerate() {
            let (from, to) = (FULL >> i, FULL >> (i + 1));
            let mut parts = Vec::new();
            for (j, k) in KERNELS.into_iter().enumerate() {
                let p = format!("dec.resblocks.{}", i * KERNELS.len() + j);
                let pair = |(n, d): (usize, usize)| {
                    Ok([
                        w.conv(&format!("{p}.convs1.{n}"), [to, to, k], same(k, d))?,
                        w.conv(&format!("{p}.convs2.{n}"), [to, to, k], same(k, 1))?,
                    ])
                };
                parts.push(
                    [1, 3, 5]
                        .into_iter()
                        .enumerate()
                        .map(pair)
                        .collect::<Result<_>>()?,
                );
            }
            // The tune comes in at each length, by as many samples as are
            // still to come of each.
            let left: usize = STEPS[i + 1..].iter().map(|(by, _)| by).product();
            let (wide, tune) = if left > 1 {
                (2 * left, ConvOptions::new([left], [left / 2], [1], 1))
            } else {
                (1, same(1, 1))
            };
            let up = format!("dec.ups.{i}");
            steps.push(Longer {
                w: w.kernel(&up, [from, to, k])?,
                bias: w.get(&format!("{up}.bias"), [to])?,
                how: ConvTransposeOptions::new([by], [(k - by) / 2], [0], [1], 1),
                tune: w.conv(&format!("dec.noise_convs.{i}"), [to, 1, wide], tune)?,
                parts,
            });
        }
        Ok(Self {
            tune: [
                w.get("dec.m_source.l_linear.weight", [1])?,
                w.get("dec.m_source.l_linear.bias", [1])?,
            ],
            before: w.conv("dec.conv_pre", [FULL, WIDE, 7], same(7, 1))?,
            who: w.conv("dec.cond", [FULL, WHO, 1], same(1, 1))?,
            steps,
            after: w.conv("dec.conv_post", [1, FULL >> STEPS.len(), 7], same(7, 1))?,
        })
    }
    fn apply(&self, z: Tensor<B, 3>, sine: Tensor<B, 3>, who: &Tensor<B, 3>) -> Tensor<B, 3> {
        let [w, bias] = self.tune.clone().map(|t| t.reshape([1, 1, 1]));
        let sine = tanh(sine * w + bias);
        let mut x = self.before.apply(z) + self.who.apply(who.clone());
        for step in &self.steps {
            let y = conv_transpose1d(
                leaky_relu(x, 0.1),
                step.w.clone(),
                Some(step.bias.clone()),
                step.how.clone(),
            );
            let y = y + step.tune.apply(sine.clone());
            let mut sum: Option<Tensor<B, 3>> = None;
            for part in &step.parts {
                let mut h = y.clone();
                for [one, two] in part {
                    let far = two.apply(leaky_relu(one.apply(leaky_relu(h.clone(), 0.1)), 0.1));
                    h = h + far;
                }
                sum = Some(match sum {
                    Some(s) => s + h,
                    None => h,
                });
            }
            x = sum.expect("three kernels") / KERNELS.len() as f32;
        }
        tanh(self.after.apply(leaky_relu(x, 0.01)))
    }
}

/// What one pass of teaching gives.
pub(crate) struct Taught<B: Backend> {
    pub sound: Tensor<B, 3>,
    /// How far what the words guess is from what the recording tells.
    pub apart: Tensor<B, 1>,
}

pub(crate) struct Make<B: Backend> {
    people: Tensor<B, 2>,
    words: Words<B>,
    real: Option<Turn<B>>,
    turns: Vec<Turn<B>>,
    sound: Sound<B>,
    who: Tensor<B, 3>,
}

impl<B: Backend> Make<B> {
    /// `teach` also loads what listens to recordings.
    pub fn load(w: &impl Source<B>, teach: bool) -> Result<Self> {
        let half = WIDE / 2;
        let turns = (0..4)
            .map(|i| Turn::load(w, &format!("flow.flows.{}", 2 * i), (half, half), 3, "post"));
        let real = || Turn::load(w, "enc_q", (SIZES, 2 * WIDE), 16, "proj");
        let who = w.get::<2>("emb_g.weight", [PEOPLE, WHO])?;
        Ok(Self {
            words: Words::load(w)?,
            real: if teach { Some(real()?) } else { None },
            turns: turns.collect::<Result<_>>()?,
            sound: Sound::load(w)?,
            who: who.clone().narrow(0, 0, 1).reshape([1, WHO, 1]),
            people: who,
        })
    }

    /// The same voice with another of the people speaking.
    pub fn by(mut self, person: usize) -> Self {
        self.who = self
            .people
            .clone()
            .narrow(0, person, 1)
            .reshape([1, WHO, 1]);
        self
    }

    /// `noise` is `[1, 192, frames]`, `sine` what [`sine`] gives.
    pub fn say(
        &self,
        said: Tensor<B, 3>,
        tune: Tensor<B, 1, Int>,
        noise: Tensor<B, 3>,
        sine: Tensor<B, 3>,
    ) -> Tensor<B, 3> {
        let [mean, wide] = self.words.apply(said, tune);
        let mut z = mean + wide.exp() * noise * 0.66666;
        for turn in self.turns.iter().rev() {
            let [a, b] = halves(z.flip([1]));
            z = Tensor::cat(vec![a.clone(), b - turn.apply(a, &self.who)], 1);
        }
        self.sound.apply(z, sine, &self.who)
    }

    /// The recording itself, through the moments it is told by.
    pub fn again(
        &self,
        sizes: Tensor<B, 3>,
        noise: Tensor<B, 3>,
        sine: Tensor<B, 3>,
    ) -> Tensor<B, 3> {
        let (z, _) = self.listen(sizes, noise, &self.who);
        self.sound.apply(z, sine, &self.who)
    }

    fn listen(
        &self,
        sizes: Tensor<B, 3>,
        noise: Tensor<B, 3>,
        who: &Tensor<B, 3>,
    ) -> (Tensor<B, 3>, Tensor<B, 3>) {
        let real = self.real.as_ref().expect("loaded to teach");
        let [mean, wide] = halves(real.apply(sizes, who));
        (mean + wide.clone().exp() * noise, wide)
    }

    /// `parts` are the frames of each line that sound is made of, and `sine`
    /// is of those. `who` says each line, by the people's numbers.
    #[expect(clippy::too_many_arguments, reason = "what a voice is taught from")]
    pub fn teach(
        &self,
        who: Tensor<B, 1, Int>,
        said: Tensor<B, 3>,
        tune: Tensor<B, 1, Int>,
        sizes: Tensor<B, 3>,
        noise: Tensor<B, 3>,
        sine: Tensor<B, 3>,
        parts: &[Range<usize>],
    ) -> Taught<B> {
        let [mean, wide] = self.words.apply(said, tune);
        let count = who.dims()[0];
        let who = self.people.clone().select(0, who).reshape([count, WHO, 1]);
        let (z, real_wide) = self.listen(sizes, noise, &who);
        let mut there = z.clone();
        for turn in &self.turns {
            let [a, b] = halves(there);
            let b = b + turn.apply(a.clone(), &who);
            there = Tensor::cat(vec![a, b], 1).flip([1]);
        }
        let off = there - mean;
        let apart = wide.clone() - real_wide - 0.5 + off.clone() * off * (wide * -2.).exp() * 0.5;
        let part =
            |(i, r): (usize, &Range<usize>)| z.clone().narrow(0, i, 1).narrow(2, r.start, r.len());
        let z = Tensor::cat(parts.iter().enumerate().map(part).collect(), 0);
        Taught {
            sound: self.sound.apply(z, sine, &who),
            // Added up over the values, and the average of the moments.
            apart: apart.mean() * WIDE as f32,
        }
    }
}

/// The tune as a sine with a little noise, and noise where there is none:
/// 320 samples for each pitch. `noise` has as many.
pub(crate) fn sine(hz: &[f32], noise: &[f32]) -> Vec<f32> {
    let mut turn = 0.0_f64;
    let one = |(i, n): (usize, &f32)| {
        let hz = hz[i / HOP];
        turn = (turn + f64::from(hz) / f64::from(RATE)).fract();
        if hz > 0. {
            0.1 * (turn * std::f64::consts::TAU).sin() as f32 + 0.003 * n
        } else {
            0.1 / 3. * n
        }
    };
    noise.iter().enumerate().map(one).collect()
}

/// The pitch as one of 255 steps by the mel scale, from 50 to 1,100 Hz. 1 is
/// none.
pub(crate) fn step(hz: f32) -> i32 {
    let mel = |hz: f32| 1_127. * (1. + hz / 700.).ln();
    if hz <= 0. {
        return 1;
    }
    let (low, high) = (mel(50.), mel(1_100.));
    ((mel(hz) - low) * 254. / (high - low) + 1.)
        .clamp(1., 255.)
        .round_ties_even() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_and_what_is_at_them_are_each_others_turn() {
        let n = 25;
        let (apart, beside) = (apart(n), beside(n));
        assert_eq!(apart[0], 10);
        assert_eq!(apart[10], 20);
        assert_eq!(apart[11], 21);
        assert_eq!(apart[12 * n + 1], 21);
        for i in 0..n {
            for d in 0..=2 * FAR {
                let j = beside[i * (2 * FAR + 1) + d] as usize;
                assert!(j == n || apart[i * n + j] == d as i32);
            }
        }
    }

    #[test]
    fn a_tune_goes_on_from_one_pitch_to_the_next() {
        let out = sine(&[100., 200., 0.], &vec![0.; 3 * HOP]);
        assert_eq!(out.len(), 960);
        // 100 Hz for 10 ms is a whole turn, and 200 Hz two.
        assert!((out[79] - 0.1).abs() < 1e-5 && (out[239] + 0.1).abs() < 1e-5);
        assert!(out[639].abs() < 1e-5 && (out[320 + 39] - 0.1).abs() < 1e-5);
        assert!(out[640..].iter().all(|x| *x == 0.));
    }

    #[test]
    fn pitch_steps_are_the_publishers() {
        assert_eq!(
            [step(0.), step(40.), step(50.), step(1_100.), step(2_000.)],
            [1, 1, 1, 255, 255]
        );
        // 1127 ln(1 + 220/700) = 307.96, between 77.75 and 1064.41.
        assert_eq!(step(220.), 60);
    }
}
