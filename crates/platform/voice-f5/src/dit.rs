//! F5-TTS v1 Base. Each attention head rotates adjacent channel pairs.
//! The conditioned and unconditional passes share the same diffusion time.
use crate::layers::*;
use anyhow::Result;
use burn::tensor::{
    Int, Tensor, TensorData,
    activation::{relu, silu, softmax},
    backend::Backend,
    module,
};

pub(crate) struct Rope<B: Backend> {
    cos: Tensor<B, 4>,
    sin: Tensor<B, 4>,
}
impl<B: Backend> Rope<B> {
    pub fn new(n: usize, device: &B::Device) -> Self {
        let mut c = Vec::with_capacity(n * 32);
        let mut s = Vec::with_capacity(n * 32);
        for i in 0..n {
            for j in 0..32 {
                let (a, b) = (i as f32 / 10000f32.powf(j as f32 / 32.)).sin_cos();
                c.push(b);
                s.push(a)
            }
        }
        let upload = |v: Vec<f32>| Tensor::from_data(TensorData::new(v, [1, 1, n, 32]), device);
        Self {
            cos: upload(c),
            sin: upload(s),
        }
    }
    fn rotate(&self, x: Tensor<B, 4>) -> Tensor<B, 4> {
        let [b, h, n, _] = x.dims();
        let pairs = x.reshape([b, h, n, 32, 2]);
        let a = pairs.clone().narrow(4, 0, 1).reshape([b, h, n, 32]);
        let d = pairs.narrow(4, 1, 1).reshape([b, h, n, 32]);
        let even = a.clone() * self.cos.clone() - d.clone() * self.sin.clone();
        let odd = d * self.cos.clone() + a * self.sin.clone();
        Tensor::stack::<5>(vec![even, odd], 4).reshape([b, h, n, 64])
    }
}
pub(crate) struct Block<B: Backend> {
    modulation: Dense<B>,
    q: Dense<B>,
    k: Dense<B>,
    v: Dense<B>,
    out: Dense<B>,
    up: Dense<B>,
    down: Dense<B>,
}
impl<B: Backend> Block<B> {
    fn load(w: &Weights<B>, i: usize) -> Result<Self> {
        let prefix = format!("transformer.transformer_blocks.{i}");
        let fc = |p: &str, input, out| w.dense(&format!("{prefix}.{p}"), input, out);
        Ok(Self {
            modulation: fc("attn_norm.linear", 1024, 6144)?,
            q: fc("attn.to_q", 1024, 1024)?,
            k: fc("attn.to_k", 1024, 1024)?,
            v: fc("attn.to_v", 1024, 1024)?,
            out: fc("attn.to_out.0", 1024, 1024)?,
            up: fc("ff.ff.0.0", 1024, 2048)?,
            down: fc("ff.ff.2", 2048, 1024)?,
        })
    }
    fn attention(&self, x: Seq<B>, rope: &Rope<B>) -> Seq<B> {
        let [b, n, _] = x.dims();
        let heads = |t: Seq<B>| t.reshape([b, n, 16, 64]).swap_dims(1, 2);
        let q = rope.rotate(heads(self.q.apply(x.clone())));
        let k = rope.rotate(heads(self.k.apply(x.clone())));
        let v = heads(self.v.apply(x));
        let scores = softmax(q.matmul(k.transpose()) / 8., 3);
        self.out
            .apply(scores.matmul(v).swap_dims(1, 2).reshape([b, n, 1024]))
    }
    pub fn apply(&self, x: Seq<B>, t: &Seq<B>, rope: &Rope<B>) -> Seq<B> {
        let m = self.modulation.apply(t.clone());
        let part = |i: usize| m.clone().narrow(2, i * 1024, 1024);
        let y = normalize(x.clone()) * (part(1) + 1.) + part(0);
        let x = x + part(2) * self.attention(y, rope);
        let y = normalize(x.clone()) * (part(4) + 1.) + part(3);
        let y = self.up.apply(y);
        let cubic = y.clone() * y.clone() * y.clone();
        let gelu = y.clone() * 0.5 * (((y + cubic * 0.044715) * 0.79788456).tanh() + 1.);
        x + part(5) * self.down.apply(gelu)
    }
}

pub(crate) struct Dit<B: Backend> {
    text: Tensor<B, 2>,
    text_blocks: Vec<ConvNext<B>>,
    input: Dense<B>,
    pos: [Conv<B>; 2],
    time: [Dense<B>; 2],
    pub blocks: Vec<Block<B>>,
    norm: Dense<B>,
    pub output: Dense<B>,
}
/// Mish. The usual ln(1 + e^y) has no gradient once e^y is past the largest
/// number, which it is from 89 on.
fn mish<B: Backend>(y: Seq<B>) -> Seq<B> {
    let softplus = relu(y.clone()) + (-y.clone().abs()).exp().log1p();
    y * softplus.tanh()
}

impl<B: Backend> Dit<B> {
    pub fn load(w: &Weights<B>) -> Result<Self> {
        let pos = |i| {
            w.conv(
                &format!("transformer.input_embed.conv_pos_embed.conv1d.{i}"),
                1024,
                1024,
                31,
                16,
            )
        };
        Ok(Self {
            text: w.get("transformer.text_embed.text_embed.weight", [2546, 512])?,
            text_blocks: (0..4)
                .map(|i| {
                    ConvNext::load(w, &format!("transformer.text_embed.text_blocks.{i}"), true)
                })
                .collect::<Result<_>>()?,
            input: w.dense("transformer.input_embed.proj", 712, 1024)?,
            pos: [pos(0)?, pos(2)?],
            time: [
                w.dense("transformer.time_embed.time_mlp.0", 256, 1024)?,
                w.dense("transformer.time_embed.time_mlp.2", 1024, 1024)?,
            ],
            blocks: (0..22).map(|i| Block::load(w, i)).collect::<Result<_>>()?,
            norm: w.dense("transformer.norm_out.linear", 1024, 2048)?,
            output: w.dense("transformer.proj_out", 1024, 100)?,
        })
    }

    // Filler positions are masked after each ConvNeXt residual. Even in the
    // null branch the mask must reflect the length of the actual text.
    pub fn text_features(&self, ids: &[i32], n: usize, drop: bool) -> Seq<B> {
        let device = self.text.device();
        let mut indices = vec![0i32; n];
        if !drop {
            for (a, b) in indices.iter_mut().zip(ids) {
                *a = b + 1;
            }
        }
        let mask: Vec<f32> = (0..n)
            .map(|i| if i < ids.len() { 1. } else { 0. })
            .collect();
        let mask = Tensor::<B, 3>::from_data(TensorData::new(mask, [1, n, 1]), &device);
        let indices = Tensor::<B, 2, Int>::from_data(TensorData::new(indices, [1, n]), &device);
        let freq: Vec<f32> = (0..256)
            .map(|j| 1. / 10000f32.powf(j as f32 / 256.))
            .collect();
        let mut pos = Vec::with_capacity(n * 512);
        for i in 0..n {
            pos.extend(freq.iter().map(|f| (i as f32 * f).cos()));
            pos.extend(freq.iter().map(|f| (i as f32 * f).sin()));
        }
        let pos = Tensor::from_data(TensorData::new(pos, [1, n, 512]), &device);
        let mut h = (module::embedding(self.text.clone(), indices) + pos) * mask.clone();
        for layer in &self.text_blocks {
            h = layer.apply(h) * mask.clone()
        }
        h
    }
    pub fn time_features(&self, t: f32) -> Seq<B> {
        let angles: Vec<f32> = (0..128)
            .map(|i| 1000. * t * (-(i as f32) * (10000f32.ln() / 127.)).exp())
            .collect();
        let data: Vec<f32> = angles
            .iter()
            .map(|a| a.sin())
            .chain(angles.iter().map(|a| a.cos()))
            .collect();
        let x = Tensor::from_data(TensorData::new(data, [1, 1, 256]), &self.text.device());
        silu(self.time[1].apply(silu(self.time[0].apply(x))))
    }
    pub fn input(&self, x: Seq<B>, cond: Seq<B>, text: Seq<B>) -> Seq<B> {
        let x = self.input.apply(Tensor::cat(vec![x, cond, text], 2));
        let mut p = x.clone();
        for conv in &self.pos {
            let y = conv.apply(p);
            p = mish(y)
        }
        x + p
    }
    pub fn final_norm(&self, x: Seq<B>, t: Seq<B>) -> Seq<B> {
        let m = self.norm.apply(t);
        normalize(x) * (m.clone().narrow(2, 0, 1024) + 1.) + m.narrow(2, 1024, 1024)
    }
    pub fn forward(
        &self,
        x: Seq<B>,
        cond: Seq<B>,
        text: Seq<B>,
        time: f32,
        rope: &Rope<B>,
    ) -> Seq<B> {
        let mut h = self.input(x, cond, text);
        let t = self.time_features(time);
        for block in &self.blocks {
            h = block.apply(h, &t, rope);
        }
        self.output.apply(self.final_norm(h, t))
    }
}

#[cfg(all(test, feature = "cpu"))]
mod tests {
    use super::*;
    use burn::backend::NdArray;

    #[test]
    fn mish_has_a_gradient_at_any_size() {
        use burn::backend::Autodiff;
        type Ad = Autodiff<NdArray>;
        let x = Tensor::<Ad, 3>::from_floats([[[-200., -1., 1., 200.]]], &Default::default());
        let x = x.require_grad();
        let y = mish(x.clone());
        let made = y.clone().into_data().into_vec::<f32>().unwrap();
        for (got, want) in made.iter().zip([0., -0.303_401_46, 0.865_098_4, 200.]) {
            assert!((got - want).abs() < 1e-5, "{got} {want}");
        }
        let slope = x.grad(&y.sum().backward()).unwrap();
        let slope = slope.into_data().into_vec::<f32>().unwrap();
        for (got, want) in slope.iter().zip([0., 0.059_216_787, 1.049_002_4, 1.]) {
            assert!((got - want).abs() < 1e-4, "{got} {want}");
        }
    }

    #[test]
    fn rotary_pairs_are_interleaved_per_head_and_frame() {
        let device = Default::default();
        let mut x = vec![0.0_f32; 2 * 2 * 64];
        x[0] = 2.;
        x[64] = 1.;
        x[192 + 3] = 1.;
        let r = Rope::<NdArray>::new(2, &device)
            .rotate(Tensor::from_data(
                TensorData::new(x, [1, 2, 2, 64]),
                &device,
            ))
            .into_data()
            .into_vec::<f32>()
            .unwrap();
        assert_eq!(r[0], 2.);
        assert_eq!(r[1], 0.);
        assert!((r[64] - 1.0_f32.cos()).abs() < 1e-6);
        assert!((r[65] - 1.0_f32.sin()).abs() < 1e-6);
        let phase = 10000_f32.powf(-1. / 32.);
        assert!((r[194] + phase.sin()).abs() < 1e-6);
        assert!((r[195] - phase.cos()).abs() < 1e-6);
    }
}

// Every dense layer, by its name in the base: the text blocks, the way in,
// the time, all of the 22 blocks and the way out. The convolutions, the
// letters and the scales of the norms are not among them.
impl<B: Backend> Dit<B> {
    pub(crate) fn targets(&mut self) -> Vec<(String, &mut Dense<B>)> {
        let mut layers = vec![];
        for (i, block) in self.text_blocks.iter_mut().enumerate() {
            let [up, down] = block.dense();
            for (key, layer) in [("pwconv1", up), ("pwconv2", down)] {
                let block = format!("transformer.text_embed.text_blocks.{i}");
                layers.push((format!("{block}.{key}"), layer));
            }
        }
        layers.push(("transformer.input_embed.proj".into(), &mut self.input));
        for (i, layer) in [0, 2].into_iter().zip(&mut self.time) {
            layers.push((format!("transformer.time_embed.time_mlp.{i}"), layer));
        }
        for (i, block) in self.blocks.iter_mut().enumerate() {
            for (key, layer) in [
                ("attn_norm.linear", &mut block.modulation),
                ("attn.to_q", &mut block.q),
                ("attn.to_k", &mut block.k),
                ("attn.to_v", &mut block.v),
                ("attn.to_out.0", &mut block.out),
                ("ff.ff.0.0", &mut block.up),
                ("ff.ff.2", &mut block.down),
            ] {
                layers.push((format!("transformer.transformer_blocks.{i}.{key}"), layer));
            }
        }
        layers.push(("transformer.norm_out.linear".into(), &mut self.norm));
        layers.push(("transformer.proj_out".into(), &mut self.output));
        layers
    }
}
