//! ContentVec: what is said, with most of who says it taken out. 768 values
//! every 20 ms. It has the shape of HuBERT Base, and all of its 12 layers are
//! used (RVC version 2).
use anyhow::Result;
use burn::tensor::{
    Tensor, TensorData,
    activation::{gelu, softmax},
    backend::Backend,
    ops::ConvOptions,
};

use crate::layers::{Conv, Dense, Norm, Source};

pub const WIDE: usize = 768;
pub(crate) const LAYERS: usize = 12;
const HEADS: usize = 12;
const EACH: usize = WIDE / HEADS;
const FRONT: [(usize, usize); 7] = [(10, 5), (3, 2), (3, 2), (3, 2), (3, 2), (2, 2), (2, 2)];

struct Layer<B: Backend> {
    q: Dense<B>,
    k: Dense<B>,
    v: Dense<B>,
    out: Dense<B>,
    between: Norm<B>,
    up: Dense<B>,
    down: Dense<B>,
    after: Norm<B>,
}

impl<B: Backend> Layer<B> {
    fn load(w: &impl Source<B>, i: usize) -> Result<Self> {
        let name = |s: &str| format!("content.encoder.layers.{i}.{s}");
        let own = |s: &str| w.dense(&name(&format!("self_attn.{s}_proj")), WIDE, WIDE);
        Ok(Self {
            q: own("q")?,
            k: own("k")?,
            v: own("v")?,
            out: own("out")?,
            between: w.norm(&name("self_attn_layer_norm"), WIDE)?,
            up: w.dense(&name("fc1"), WIDE, 4 * WIDE)?,
            down: w.dense(&name("fc2"), 4 * WIDE, WIDE)?,
            after: w.norm(&name("final_layer_norm"), WIDE)?,
        })
    }
    fn apply(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        let [b, n, _] = x.dims();
        let heads = |t: Tensor<B, 3>| t.reshape([b, n, HEADS, EACH]).swap_dims(1, 2);
        let q = heads(self.q.apply(x.clone())) / (EACH as f32).sqrt();
        let k = heads(self.k.apply(x.clone()));
        let v = heads(self.v.apply(x.clone()));
        let y = softmax(q.matmul(k.transpose()), 3).matmul(v);
        let y = self.out.apply(y.swap_dims(1, 2).reshape([b, n, WIDE]));
        let x = self.between.apply(x + y);
        let y = self.down.apply(gelu(self.up.apply(x.clone())));
        self.after.apply(x + y)
    }
}

pub(crate) struct Content<B: Backend> {
    front: Vec<Conv<B>>,
    first: Norm<B>,
    norm: Norm<B>,
    widen: Dense<B>,
    place: Conv<B>,
    before: Norm<B>,
    layers: Vec<Layer<B>>,
}

impl<B: Backend> Content<B> {
    pub fn load(w: &impl Source<B>) -> Result<Self> {
        let front = FRONT.iter().enumerate().map(|(i, (k, stride))| {
            let from = if i == 0 { 1 } else { 512 };
            w.conv(
                &format!("content.feature_extractor.conv_layers.{i}.0"),
                [512, from, *k],
                ConvOptions::new([*stride], [0], [1], 1),
            )
        });
        Ok(Self {
            front: front.collect::<Result<_>>()?,
            first: w.norm("content.feature_extractor.conv_layers.0.2", 512)?,
            norm: w.norm("content.layer_norm", 512)?,
            widen: w.dense("content.post_extract_proj", 512, WIDE)?,
            place: w.conv(
                "content.encoder.pos_conv.0",
                [WIDE, WIDE / 16, 128],
                ConvOptions::new([1], [64], [1], 16),
            )?,
            before: w.norm("content.encoder.layer_norm", WIDE)?,
            layers: (0..LAYERS)
                .map(|i| Layer::load(w, i))
                .collect::<Result<_>>()?,
        })
    }

    /// `[frames, 768]` for 16 kHz samples.
    pub fn apply(&self, samples: &[f32], device: &B::Device) -> Tensor<B, 2> {
        let data = TensorData::new(samples.to_vec(), [1, 1, samples.len()]);
        let mut x = Tensor::<B, 3>::from_data(data, device);
        for (i, conv) in self.front.iter().enumerate() {
            x = conv.apply(x);
            if i == 0 {
                x = self.first.along(x);
            }
            x = gelu(x);
        }
        let x = self.widen.apply(self.norm.apply(x.swap_dims(1, 2)));
        let n = x.dims()[1];
        // An even kernel gives a frame too many, and the last one goes.
        let place = self.place.apply(x.clone().swap_dims(1, 2)).narrow(2, 0, n);
        let mut x = self.before.apply(x + gelu(place).swap_dims(1, 2));
        for layer in &self.layers {
            x = layer.apply(x);
        }
        x.squeeze_dim::<2>(0)
    }
}
