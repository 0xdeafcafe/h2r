//! kNN-VC's HiFi-GAN: rows of WavLM, 20 ms each, to samples at 16 kHz.
use anyhow::Result;
use burn::tensor::{
    Tensor,
    activation::leaky_relu,
    backend::Backend,
    module,
    ops::{ConvOptions, ConvTransposeOptions},
};

use crate::layers::{Conv, Dense, Source, Weights};

/// How much longer each step makes it, and its kernel. 320 in all.
const STEPS: [(usize, usize); 4] = [(10, 20), (8, 16), (2, 4), (2, 4)];
const KERNELS: [usize; 3] = [3, 7, 11];
const WIDE: usize = 512;

struct Longer<B: Backend> {
    w: Tensor<B, 3>,
    bias: Tensor<B, 1>,
    how: ConvTransposeOptions<1>,
    /// For each kernel, three pairs of convolutions.
    parts: Vec<Vec<[Conv<B>; 2]>>,
}

pub(crate) struct Speak<B: Backend> {
    first: Dense<B>,
    before: Conv<B>,
    steps: Vec<Longer<B>>,
    after: Conv<B>,
}

impl<B: Backend> Speak<B> {
    pub fn load(w: &Weights<B>) -> Result<Self> {
        let plain = |k: usize, d: usize| ConvOptions::new([1], [(k * d - d) / 2], [d], 1);
        let mut steps = Vec::new();
        for (i, (by, k)) in STEPS.into_iter().enumerate() {
            let (from, to) = (WIDE >> i, WIDE >> (i + 1));
            let up = format!("say.ups.{i}");
            let mut parts = Vec::new();
            for (j, k) in KERNELS.into_iter().enumerate() {
                let p = format!("say.resblocks.{}", i * KERNELS.len() + j);
                let pair = |(n, d): (usize, usize)| {
                    Ok([
                        w.conv(&format!("{p}.convs1.{n}"), [to, to, k], plain(k, d))?,
                        w.conv(&format!("{p}.convs2.{n}"), [to, to, k], plain(k, 1))?,
                    ])
                };
                let three = [1, 3, 5].into_iter().enumerate().map(pair);
                parts.push(three.collect::<Result<_>>()?);
            }
            steps.push(Longer {
                w: w.get(&format!("{up}.weight"), [from, to, k])?,
                bias: w.get(&format!("{up}.bias"), [to])?,
                how: ConvTransposeOptions::new([by], [(k - by) / 2], [0], [1], 1),
                parts,
            });
        }
        Ok(Self {
            first: w.dense("say.lin_pre", 1_024, WIDE)?,
            before: w.conv("say.conv_pre", [WIDE, WIDE, 7], plain(7, 1))?,
            steps,
            after: w.conv("say.conv_post", [1, WIDE >> STEPS.len(), 7], plain(7, 1))?,
        })
    }

    pub fn apply(&self, rows: Tensor<B, 2>) -> Tensor<B, 1> {
        let x = self.first.apply(rows.unsqueeze_dim::<3>(0));
        let mut x = self.before.apply(x.swap_dims(1, 2));
        for step in &self.steps {
            let y = module::conv_transpose1d(
                leaky_relu(x, 0.1),
                step.w.clone(),
                Some(step.bias.clone()),
                step.how.clone(),
            );
            let mut sum = y.zeros_like();
            for part in &step.parts {
                let mut h = y.clone();
                for [one, two] in part {
                    let far = two.apply(leaky_relu(one.apply(leaky_relu(h.clone(), 0.1)), 0.1));
                    h = h + far;
                }
                sum = sum + h;
            }
            x = sum / KERNELS.len() as f32;
        }
        self.after.apply(leaky_relu(x, 0.01)).tanh().flatten(0, 2)
    }
}
