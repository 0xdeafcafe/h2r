//! The layers the networks are made of. Dense layers take
//! `[batch, frames, values]`, convolutions `[batch, values, frames]`.
use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};
use burn::tensor::{Tensor, TensorData, backend::Backend, module, ops::ConvOptions};
use safetensors::{Dtype, SafeTensors};

/// Where the numbers of a network come from.
pub(crate) trait Source<B: Backend> {
    /// A tensor's own shape, and its numbers in a row.
    fn flat(&self, key: &str) -> Result<(Vec<usize>, Tensor<B, 1>)>;
    fn has(&self, key: &str) -> bool;

    /// A tensor of `shape`. Sides of one don't count.
    fn get<const N: usize>(&self, key: &str, shape: [usize; N]) -> Result<Tensor<B, N>> {
        let (own, x) = self.flat(key)?;
        let short = |s: &[usize]| s.iter().copied().filter(|n| *n != 1).collect::<Vec<_>>();
        ensure!(
            short(&own) == short(&shape),
            "{key}: expected {shape:?}, got {own:?}"
        );
        Ok(x.reshape(shape))
    }
    fn dense(&self, p: &str, from: usize, to: usize) -> Result<Dense<B>> {
        Ok(Dense {
            w: self.get(&format!("{p}.weight"), [to, from])?.transpose(),
            bias: self.get(&format!("{p}.bias"), [to])?.reshape([1, 1, to]),
        })
    }
    /// A kernel, or one kept as a direction and a length for each first index
    /// (`torch.nn.utils.weight_norm`).
    fn kernel(&self, p: &str, shape: [usize; 3]) -> Result<Tensor<B, 3>> {
        let way = format!("{p}.weight_v");
        if !self.has(&way) {
            return self.get(&format!("{p}.weight"), shape);
        }
        let v = self.get(&way, shape)?;
        let g = self.get(&format!("{p}.weight_g"), [shape[0], 1, 1])?;
        let long = (v.clone() * v.clone()).sum_dim(2).sum_dim(1).sqrt();
        Ok(v * (g / long.clamp_min(1e-12)))
    }
    /// `shape` is out, in for each group, and the kernel.
    fn conv(&self, p: &str, shape: [usize; 3], how: ConvOptions<1>) -> Result<Conv<B>> {
        let bias = format!("{p}.bias");
        Ok(Conv {
            w: self.kernel(p, shape)?,
            bias: if self.has(&bias) {
                Some(self.get(&bias, [shape[0]])?)
            } else {
                None
            },
            how,
        })
    }
    fn norm(&self, p: &str, n: usize) -> Result<Norm<B>> {
        self.norm_of(&format!("{p}.weight"), &format!("{p}.bias"), n)
    }
    fn norm_of(&self, w: &str, bias: &str, n: usize) -> Result<Norm<B>> {
        Ok(Norm {
            w: self.get(w, [n])?.reshape([1, 1, n]),
            bias: self.get(bias, [n])?.reshape([1, 1, n]),
        })
    }
}

/// A file of weights.
pub(crate) struct Weights<'a, B: Backend> {
    pub file: &'a SafeTensors<'a>,
    pub device: &'a B::Device,
    /// What every name in it begins with.
    pub under: &'a str,
}

impl<B: Backend> Source<B> for Weights<'_, B> {
    fn flat(&self, key: &str) -> Result<(Vec<usize>, Tensor<B, 1>)> {
        let name = format!("{}{key}", self.under);
        let t = self
            .file
            .tensor(&name)
            .with_context(|| format!("no {name}"))?;
        ensure!(
            t.dtype() == Dtype::F32,
            "{key}: expected 32 bits, got {:?}",
            t.dtype()
        );
        let v: Vec<f32> = t
            .data()
            .chunks_exact(4)
            .map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
            .collect();
        let count = v.len();
        let x = Tensor::from_data(TensorData::new(v, [count]), self.device);
        Ok((t.shape().to_vec(), x))
    }
    fn has(&self, key: &str) -> bool {
        self.file.tensor(&format!("{}{key}", self.under)).is_ok()
    }
}

/// Weights in memory, each in a row: what is taught.
pub(crate) type Leaves<B> = BTreeMap<String, (Vec<usize>, Tensor<B, 1>)>;

impl<B: Backend> Source<B> for Leaves<B> {
    fn flat(&self, key: &str) -> Result<(Vec<usize>, Tensor<B, 1>)> {
        self.get_key_value(key)
            .map(|(_, v)| v.clone())
            .with_context(|| format!("no {key}"))
    }
    fn has(&self, key: &str) -> bool {
        self.contains_key(key)
    }
}

pub(crate) struct Dense<B: Backend> {
    w: Tensor<B, 2>,
    bias: Tensor<B, 3>,
}
impl<B: Backend> Dense<B> {
    pub fn apply(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        let [b, t, c] = x.dims();
        let to = self.bias.dims()[2];
        let y = x.reshape([b * t, c]).matmul(self.w.clone());
        y.reshape([b, t, to]) + self.bias.clone()
    }
}

pub(crate) struct Conv<B: Backend> {
    w: Tensor<B, 3>,
    bias: Option<Tensor<B, 1>>,
    how: ConvOptions<1>,
}
impl<B: Backend> Conv<B> {
    pub fn apply(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        module::conv1d(x, self.w.clone(), self.bias.clone(), self.how.clone())
    }
}

/// Over the last side.
pub(crate) struct Norm<B: Backend> {
    w: Tensor<B, 3>,
    bias: Tensor<B, 3>,
}
impl<B: Backend> Norm<B> {
    pub fn apply(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        let y = x.clone() - x.mean_dim(2);
        let var = (y.clone() * y.clone()).mean_dim(2);
        y / (var + 1e-5).sqrt() * self.w.clone() + self.bias.clone()
    }
    /// Over `[batch, values, frames]`, each frame alone.
    pub fn across(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        self.apply(x.swap_dims(1, 2)).swap_dims(1, 2)
    }
    /// Over `[batch, values, frames]`, each value along the line.
    pub fn along(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        let y = x.clone() - x.mean_dim(2);
        let var = (y.clone() * y.clone()).mean_dim(2);
        y / (var + 1e-5).sqrt() * self.w.clone().swap_dims(1, 2) + self.bias.clone().swap_dims(1, 2)
    }
}

/// A convolution that keeps the length: `k` wide, every `d`th.
pub(crate) fn same(k: usize, d: usize) -> ConvOptions<1> {
    ConvOptions::new([1], [(k * d - d) / 2], [d], 1)
}
