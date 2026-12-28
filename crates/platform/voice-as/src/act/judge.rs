//! What a voice is taught against: nine networks that tell a real sound from
//! a made one, one on the samples as they come and eight on every 2nd to
//! every 37th.
use anyhow::Result;
use burn::tensor::{Tensor, activation::leaky_relu, backend::Backend, ops::ConvOptions};

use crate::layers::{Conv, Source, same};

const EVERY: [usize; 8] = [2, 3, 5, 7, 11, 17, 23, 37];

/// What one network thinks at each step. The last is its verdict.
pub(crate) type Thought<B> = Vec<Tensor<B, 3>>;

struct One<B: Backend> {
    /// Looks at every so many samples as lines of their own.
    every: usize,
    layers: Vec<Conv<B>>,
}
pub(crate) struct Against<B: Backend>(Vec<One<B>>);

impl<B: Backend> Against<B> {
    pub fn load(w: &impl Source<B>) -> Result<Self> {
        let mut all = Vec::new();
        for i in 0..=EVERY.len() {
            let name = |j: usize| format!("discriminators.{i}.convs.{j}");
            let last = format!("discriminators.{i}.conv_post");
            let mut layers = Vec::new();
            let mut from = 1;
            if i == 0 {
                let parts = [
                    (16, 15, 1, 1),
                    (64, 41, 4, 4),
                    (256, 41, 4, 16),
                    (1_024, 41, 4, 64),
                    (1_024, 41, 4, 256),
                    (1_024, 5, 1, 1),
                ];
                for (j, (to, k, by, groups)) in parts.into_iter().enumerate() {
                    let how = ConvOptions::new([by], [k / 2], [1], groups);
                    layers.push(w.conv(&name(j), [to, from / groups, k], how)?);
                    from = to;
                }
            } else {
                for (j, to) in [32, 128, 512, 1_024, 1_024].into_iter().enumerate() {
                    let by = if j < 4 { 3 } else { 1 };
                    let how = ConvOptions::new([by], [2], [1], 1);
                    layers.push(w.conv(&name(j), [to, from, 5], how)?);
                    from = to;
                }
            }
            layers.push(w.conv(&last, [1, from, 3], same(3, 1))?);
            let every = if i == 0 { 1 } else { EVERY[i - 1] };
            all.push(One { every, layers });
        }
        Ok(Self(all))
    }

    /// `[batch, 1, samples]`.
    pub fn apply(&self, x: &Tensor<B, 3>) -> Vec<Thought<B>> {
        self.0.iter().map(|one| one.apply(x.clone())).collect()
    }
}
impl<B: Backend> One<B> {
    fn apply(&self, mut x: Tensor<B, 3>) -> Thought<B> {
        let [b, _, n] = x.dims();
        if self.every > 1 {
            let whole = n.next_multiple_of(self.every);
            if whole > n {
                let more = whole - n;
                let end = x.clone().narrow(2, n - 1 - more, more).flip([2]);
                x = Tensor::cat(vec![x, end], 2);
            }
            // Each of the lines is a line of the batch.
            let x4 = x
                .reshape([b, whole / self.every, self.every])
                .swap_dims(1, 2);
            x = x4.reshape([b * self.every, 1, whole / self.every]);
        }
        let mut out = Vec::new();
        for (i, layer) in self.layers.iter().enumerate() {
            x = layer.by_groups(x);
            if i + 1 < self.layers.len() {
                x = leaky_relu(x, 0.1);
            }
            out.push(x.clone());
        }
        out
    }
}

/// How badly the networks tell `real` from `made`.
pub(crate) fn caught<B: Backend>(real: &[Thought<B>], made: &[Thought<B>]) -> Tensor<B, 1> {
    let verdict = |t: &Thought<B>| t.last().expect("a verdict").clone();
    let each = real.iter().zip(made).map(|(r, m)| {
        let (r, m) = (verdict(r) - 1., verdict(m));
        (r.clone() * r).mean() + (m.clone() * m).mean()
    });
    each.reduce(|a, b| a + b).expect("nine networks")
}
/// How badly `made` passes for real.
pub(crate) fn fooled<B: Backend>(made: &[Thought<B>]) -> Tensor<B, 1> {
    let each = made.iter().map(|t| {
        let v = t.last().expect("a verdict").clone() - 1.;
        (v.clone() * v).mean()
    });
    each.reduce(|a, b| a + b).expect("nine networks")
}
/// How unlike the two are at every step.
pub(crate) fn unlike<B: Backend>(real: &[Thought<B>], made: &[Thought<B>]) -> Tensor<B, 1> {
    let pairs = real.iter().flatten().zip(made.iter().flatten());
    let each = pairs.map(|(r, m)| (r.clone().detach() - m.clone()).abs().mean());
    each.reduce(|a, b| a + b).expect("nine networks") * 2.
}
