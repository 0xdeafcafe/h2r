//! F5 and Vocos use [out, in] dense weights and [out, in/groups, kernel]
//! convolutions. Keep activations in [batch, frames, channels] throughout.
use anyhow::{Context, Result, ensure};
use burn::tensor::{Tensor, TensorData, backend::Backend, module, ops::ConvOptions};
use half::f16;
use safetensors::{Dtype, SafeTensors};

pub(crate) type Seq<B> = Tensor<B, 3>;

pub(crate) struct Weights<'a, B: Backend> {
    pub file: SafeTensors<'a>,
    pub device: &'a B::Device,
}

impl<B: Backend> Weights<'_, B> {
    pub fn get<const N: usize>(&self, key: &str, shape: [usize; N]) -> Result<Tensor<B, N>> {
        let t = self
            .file
            .tensor(key)
            .with_context(|| format!("reading {key}"))?;
        ensure!(
            t.shape() == shape,
            "{key}: expected {shape:?}, got {:?}",
            t.shape()
        );
        let v: Vec<f32> = match t.dtype() {
            Dtype::F16 => t
                .data()
                .chunks_exact(2)
                .map(|x| f16::from_le_bytes([x[0], x[1]]).to_f32())
                .collect(),
            Dtype::F32 => t
                .data()
                .chunks_exact(4)
                .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
                .collect(),
            d => anyhow::bail!("unsupported {d:?} tensor {key}"),
        };
        Ok(Tensor::from_data(TensorData::new(v, shape), self.device))
    }
    pub fn dense(&self, p: &str, input: usize, out: usize) -> Result<Dense<B>> {
        Ok(Dense {
            lora: None,
            w: self.get(&format!("{p}.weight"), [out, input])?.transpose(),
            bias: self.get(&format!("{p}.bias"), [out])?.reshape([1, 1, out]),
        })
    }
    pub fn conv(
        &self,
        p: &str,
        input: usize,
        out: usize,
        k: usize,
        groups: usize,
    ) -> Result<Conv<B>> {
        Ok(Conv {
            w: self.get(&format!("{p}.weight"), [out, input / groups, k])?,
            bias: self.get(&format!("{p}.bias"), [out])?,
            groups,
        })
    }
    pub fn norm(&self, p: &str) -> Result<Norm<B>> {
        Ok(Norm {
            w: self
                .get(&format!("{p}.weight"), [512])?
                .reshape([1, 1, 512]),
            bias: self.get(&format!("{p}.bias"), [512])?.reshape([1, 1, 512]),
        })
    }
}

pub(crate) struct Dense<B: Backend> {
    pub lora: Option<[Tensor<B, 2>; 2]>,
    pub w: Tensor<B, 2>,
    bias: Seq<B>,
}
impl<B: Backend> Dense<B> {
    pub fn apply(&self, x: Seq<B>) -> Seq<B> {
        let [b, t, c] = x.dims();
        let x = x.reshape([b * t, c]);
        let mut out = x.clone().matmul(self.w.clone());
        if let Some([a, b]) = &self.lora {
            out = out + x.matmul(a.clone()).matmul(b.clone());
        }
        out.reshape([b, t, self.bias.dims()[2]]) + self.bias.clone()
    }
}

pub(crate) struct Conv<B: Backend> {
    w: Seq<B>,
    bias: Tensor<B, 1>,
    groups: usize,
}
impl<B: Backend> Conv<B> {
    pub fn apply(&self, x: Seq<B>) -> Seq<B> {
        let pad = self.w.dims()[2] / 2;
        module::conv1d(
            x.transpose(),
            self.w.clone(),
            Some(self.bias.clone()),
            ConvOptions::new([1], [pad], [1], self.groups),
        )
        .transpose()
    }
}
pub(crate) fn normalize<B: Backend>(x: Seq<B>) -> Seq<B> {
    let y = x.clone() - x.mean_dim(2);
    let var = (y.clone() * y.clone()).mean_dim(2);
    y / (var + 1e-6).sqrt()
}

pub(crate) struct Norm<B: Backend> {
    w: Seq<B>,
    bias: Seq<B>,
}
impl<B: Backend> Norm<B> {
    pub fn apply(&self, x: Seq<B>) -> Seq<B> {
        normalize(x) * self.w.clone() + self.bias.clone()
    }
}

pub(crate) struct ConvNext<B: Backend> {
    dw: Conv<B>,
    norm: Norm<B>,
    up: Dense<B>,
    down: Dense<B>,
    gain: Seq<B>,
    grn_bias: Option<Seq<B>>,
}
impl<B: Backend> ConvNext<B> {
    pub fn load(w: &Weights<B>, p: &str, text: bool) -> Result<Self> {
        let n = if text { 1024 } else { 1536 };
        let (gain, grn_bias) = if text {
            (
                w.get(&format!("{p}.grn.gamma"), [1, 1, n])?,
                Some(w.get(&format!("{p}.grn.beta"), [1, 1, n])?),
            )
        } else {
            (
                w.get(&format!("{p}.gamma"), [512])?.reshape([1, 1, 512]),
                None,
            )
        };
        Ok(Self {
            dw: w.conv(&format!("{p}.dwconv"), 512, 512, 7, 512)?,
            norm: w.norm(&format!("{p}.norm"))?,
            up: w.dense(&format!("{p}.pwconv1"), 512, n)?,
            down: w.dense(&format!("{p}.pwconv2"), n, 512)?,
            gain,
            grn_bias,
        })
    }
    pub fn apply(&self, x: Seq<B>) -> Seq<B> {
        let h = self.norm.apply(self.dw.apply(x.clone()));
        let y = burn::tensor::activation::gelu(self.up.apply(h));
        let out = if let Some(bias) = &self.grn_bias {
            // A channel that is silent in every frame has no slope at its root:
            // the speck keeps the gradient a number.
            let g = ((y.clone() * y.clone()).sum_dim(1) + 1e-20).sqrt();
            let n = g.clone() / (g.mean_dim(2) + 1e-6);
            self.down
                .apply(y.clone() + self.gain.clone() * (y * n) + bias.clone())
        } else {
            self.down.apply(y) * self.gain.clone()
        };
        x + out
    }
    /// The two dense layers, in turn.
    pub fn dense(&mut self) -> [&mut Dense<B>; 2] {
        [&mut self.up, &mut self.down]
    }
}

#[cfg(all(test, feature = "cpu"))]
mod tests {
    use super::*;
    use burn::backend::NdArray;

    #[test]
    fn depthwise_preserves_channel_order_and_zero_padding() {
        let device = Default::default();
        let conv = Conv::<NdArray> {
            w: Tensor::from_floats([[[1., 2., 3.]], [[0., 1., 0.]]], &device),
            bias: Tensor::from_floats([0., 1.], &device),
            groups: 2,
        };
        let x = Tensor::from_floats([[[2., 4.], [3., 8.], [5., 10.]]], &device);
        let y = conv.apply(x).into_data().into_vec::<f32>().unwrap();
        assert_eq!(y, [13., 5., 23., 9., 13., 11.]);
    }

    #[test]
    fn a_channel_silent_in_every_frame_has_a_gradient_that_is_a_number() {
        use burn::backend::Autodiff;
        type Ad = Autodiff<NdArray>;
        let device = Default::default();
        // The second of the wide layer's two channels is far below nothing.
        let up = Tensor::<Ad, 2>::from_floats([[1., -400.]], &device).require_grad();
        let block = ConvNext::<Ad> {
            dw: Conv {
                w: Tensor::from_floats([[[1.]]], &device),
                bias: Tensor::from_floats([0.], &device),
                groups: 1,
            },
            norm: Norm {
                w: Tensor::from_floats([[[0.]]], &device),
                bias: Tensor::from_floats([[[1.]]], &device),
            },
            up: Dense {
                lora: None,
                w: up.clone(),
                bias: Tensor::from_floats([[[0., 0.]]], &device),
            },
            down: Dense {
                lora: None,
                w: Tensor::from_floats([[1.], [1.]], &device),
                bias: Tensor::from_floats([[[0.]]], &device),
            },
            gain: Tensor::from_floats([[[1., 1.]]], &device),
            grn_bias: Some(Tensor::from_floats([[[0., 0.]]], &device)),
        };
        let x = Tensor::from_floats([[[2.], [3.]]], &device);
        let grads = block.apply(x).sum().backward();
        let got = up
            .grad(&grads)
            .unwrap()
            .into_data()
            .into_vec::<f32>()
            .unwrap();
        assert!(got.iter().all(|v| v.is_finite()), "{got:?}");
    }
}
