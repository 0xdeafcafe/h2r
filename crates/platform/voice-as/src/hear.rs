//! WavLM-Large up to its sixth layer: 1,024 values every 20 ms that tell both
//! what is said and who says it. Nothing after that layer is kept, as kNN-VC
//! uses that one alone.
use anyhow::Result;
use burn::tensor::{
    Int, Tensor, TensorData,
    activation::{gelu, sigmoid, softmax},
    backend::Backend,
    module,
    ops::ConvOptions,
};

use crate::layers::{Conv, Dense, Norm, Source, Weights};

/// Layers kept, of 24.
pub const LAYERS: usize = 6;
const WIDE: usize = 1_024;
const HEADS: usize = 16;
const EACH: usize = WIDE / HEADS;
/// Kernel and stride of each convolution on the samples.
const FRONT: [(usize, usize); 7] = [(10, 5), (3, 2), (3, 2), (3, 2), (3, 2), (2, 2), (2, 2)];
const BUCKETS: usize = 320;
const FURTHEST: f64 = 800.;

struct Layer<B: Backend> {
    before: Norm<B>,
    q: Dense<B>,
    k: Dense<B>,
    v: Dense<B>,
    out: Dense<B>,
    gate: Dense<B>,
    lean: Tensor<B, 4>,
    between: Norm<B>,
    up: Dense<B>,
    down: Dense<B>,
}

pub(crate) struct Hear<B: Backend> {
    front: Vec<(Conv<B>, Norm<B>)>,
    norm: Norm<B>,
    widen: Dense<B>,
    place: Conv<B>,
    apart: Tensor<B, 2>,
    layers: Vec<Layer<B>>,
}

/// Which of the 320 learnt distances a frame `far` later (or earlier) has.
fn bucket(far: i64) -> i32 {
    const SIDE: f64 = (BUCKETS / 2) as f64;
    const EXACT: f64 = SIDE / 2.;
    let d = far.unsigned_abs() as f64;
    let near = if d < EXACT {
        d
    } else {
        let grown = (d / EXACT).ln() / (FURTHEST / EXACT).ln() * (SIDE - EXACT);
        (EXACT + grown.trunc()).min(SIDE - 1.)
    };
    near as i32 + if far > 0 { SIDE as i32 } else { 0 }
}

impl<B: Backend> Layer<B> {
    fn load(w: &Weights<B>, i: usize) -> Result<Self> {
        let name = |s: &str| format!("hear.encoder.layers.{i}.{s}");
        let own = |s: &str| w.dense(&name(&format!("self_attn.{s}_proj")), WIDE, WIDE);
        Ok(Self {
            before: w.norm(&name("self_attn_layer_norm"), WIDE)?,
            q: own("q")?,
            k: own("k")?,
            v: own("v")?,
            out: own("out")?,
            gate: w.dense(&name("self_attn.grep_linear"), EACH, 8)?,
            lean: w.get(&name("self_attn.grep_a"), [1, HEADS, 1, 1])?,
            between: w.norm(&name("final_layer_norm"), WIDE)?,
            up: w.dense(&name("fc1"), WIDE, 4 * WIDE)?,
            down: w.dense(&name("fc2"), 4 * WIDE, WIDE)?,
        })
    }

    /// `apart` is `[1, heads, frames, frames]`.
    fn apply(&self, x: Tensor<B, 3>, apart: &Tensor<B, 4>) -> Tensor<B, 3> {
        let [b, n, _] = x.dims();
        let heads = |t: Tensor<B, 3>| t.reshape([b, n, HEADS, EACH]).swap_dims(1, 2);
        let y = self.before.apply(x.clone());
        // How much the distance counts is told from what goes in, not from q.
        let each = heads(y.clone()).reshape([b * HEADS, n, EACH]);
        let gates = self.gate.apply(each).reshape([b, HEADS, n, 2, 4]);
        let gates = sigmoid(gates.sum_dim(4).reshape([b, HEADS, n, 2]));
        let one = gates.clone().narrow(3, 0, 1);
        let two = gates.narrow(3, 1, 1);
        let count = one * (two * self.lean.clone() - 1.) + 2.;
        let q = heads(self.q.apply(y.clone()));
        let k = heads(self.k.apply(y.clone()));
        let v = heads(self.v.apply(y));
        let scores = q.matmul(k.transpose()) / (EACH as f32).sqrt() + count * apart.clone();
        let y = softmax(scores, 3).matmul(v);
        let x = x + self.out.apply(y.swap_dims(1, 2).reshape([b, n, WIDE]));
        let y = self.up.apply(self.between.apply(x.clone()));
        x + self.down.apply(gelu(y))
    }
}

impl<B: Backend> Hear<B> {
    pub fn load(w: &Weights<B>) -> Result<Self> {
        let front = FRONT.iter().enumerate().map(|(i, (k, stride))| {
            let p = format!("hear.feature_extractor.conv_layers.{i}");
            let how = ConvOptions::new([*stride], [0], [1], 1);
            let from = if i == 0 { 1 } else { 512 };
            Ok((
                w.conv(&format!("{p}.0"), [512, from, *k], how)?,
                w.norm(&format!("{p}.2.1"), 512)?,
            ))
        });
        Ok(Self {
            front: front.collect::<Result<_>>()?,
            norm: w.norm("hear.layer_norm", 512)?,
            widen: w.dense("hear.post_extract_proj", 512, WIDE)?,
            place: w.conv(
                "hear.encoder.pos_conv.0",
                [WIDE, WIDE / 16, 128],
                ConvOptions::new([1], [64], [1], 16),
            )?,
            apart: w.get(
                "hear.encoder.layers.0.self_attn.relative_attention_bias.weight",
                [BUCKETS, HEADS],
            )?,
            layers: (0..LAYERS)
                .map(|i| Layer::load(w, i))
                .collect::<Result<_>>()?,
        })
    }

    /// Rows of 1,024 for 16 kHz samples: `[frames, 1024]`.
    pub fn apply(&self, samples: &[f32], device: &B::Device) -> Tensor<B, 2> {
        let data = TensorData::new(samples.to_vec(), [1, 1, samples.len()]);
        let mut x = Tensor::<B, 3>::from_data(data, device);
        for (conv, norm) in &self.front {
            x = gelu(norm.apply(conv.apply(x).swap_dims(1, 2))).swap_dims(1, 2);
        }
        let x = self.widen.apply(self.norm.apply(x.swap_dims(1, 2)));
        let n = x.dims()[1];
        // An even kernel gives a frame too many, and the last one goes.
        let place = self.place.apply(x.clone().swap_dims(1, 2)).narrow(2, 0, n);
        let mut x = x + gelu(place).swap_dims(1, 2);
        let far: Vec<i32> = (0..n as i64)
            .flat_map(|i| (0..n as i64).map(move |j| bucket(j - i)))
            .collect();
        let far = Tensor::<B, 2, Int>::from_data(TensorData::new(far, [n, n]), device);
        let apart = module::embedding(self.apart.clone(), far)
            .permute([2, 0, 1])
            .unsqueeze_dim::<4>(0);
        for layer in &self.layers {
            x = layer.apply(x, &apart);
        }
        x.reshape([n, WIDE])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_frames_have_a_distance_each_and_far_ones_share() {
        assert_eq!(bucket(0), 0);
        assert_eq!(bucket(-1), 1);
        assert_eq!(bucket(1), 161);
        assert_eq!(bucket(-79), 79);
        assert_eq!(bucket(-80), 80);
        assert_eq!(bucket(-81), 80);
        assert_eq!(bucket(-800), 159);
        assert_eq!(bucket(5_000), 319);
    }
}
