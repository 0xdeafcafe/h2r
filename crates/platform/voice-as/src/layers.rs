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
    /// Whether what is made of these is taught, and not only used.
    fn taught(&self) -> bool {
        false
    }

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
            taught: self.taught(),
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
    fn taught(&self) -> bool {
        true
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
    taught: bool,
}
impl<B: Backend> Conv<B> {
    pub fn apply(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        if self.taught {
            return self.product(x);
        }
        module::conv1d(x, self.w.clone(), self.bias.clone(), self.how.clone())
    }
    /// The same as a convolution, for a layer that is taught. The slope of
    /// a convolution's kernel is slow to find in Burn: ten times as slow for
    /// what [`crate::act`] teaches against. Here each window of the sound is
    /// cut out by one plain convolution, and the rest is a product.
    fn product(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        let groups = self.how.groups;
        let ([b, c, t], [to, from, k]) = (x.dims(), self.w.dims());
        let cut = Tensor::<B, 2>::eye(k, &x.device()).reshape([k, 1, k]);
        let mut how = self.how.clone();
        how.groups = 1;
        let seen = module::conv1d(x.reshape([b * c, 1, t]), cut, None, how);
        let n = seen.dims()[2];
        let seen = seen.reshape([b, groups, from * k, n]);
        let seen = seen
            .permute([1, 0, 3, 2])
            .reshape([groups, b * n, from * k]);
        let w = self.w.clone().reshape([groups, to / groups, from * k]);
        let y = seen.matmul(w.swap_dims(1, 2));
        let y = y.reshape([groups, b, n, to / groups]);
        let y = y.permute([1, 0, 3, 2]).reshape([b, to, n]);
        match &self.bias {
            Some(bias) => y + bias.clone().reshape([1, to, 1]),
            None => y,
        }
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

#[cfg(all(test, feature = "cpu"))]
mod tests {
    use super::*;

    #[test]
    fn a_layer_is_the_same_when_it_is_taught() {
        type B = burn::backend::Autodiff<burn::backend::NdArray>;
        let device = Default::default();
        let some =
            |n: usize, by: f32| -> Vec<f32> { (0..n).map(|i| (i as f32 * by).sin()).collect() };
        // 6 values in to 9 out in 3 groups, 5 wide, every 4th.
        let run = |taught: bool| {
            let up = |v: Vec<f32>, shape: [usize; 3]| {
                Tensor::<B, 3>::from_data(TensorData::new(v, shape), &device).require_grad()
            };
            let (w, x) = (up(some(90, 0.7), [9, 2, 5]), up(some(276, 1.3), [2, 6, 23]));
            let layer = Conv {
                w: w.clone(),
                bias: Some(Tensor::from_data(
                    TensorData::new(some(9, 2.), [9]),
                    &device,
                )),
                how: ConvOptions::new([4], [2], [1], 3),
                taught,
            };
            let y = layer.apply(x.clone());
            let slopes = (y.clone() * y.clone()).sum().backward();
            let all = [
                y.inner(),
                w.grad(&slopes).unwrap(),
                x.grad(&slopes).unwrap(),
            ];
            all.map(|t| t.into_data().to_vec::<f32>().unwrap())
        };
        for (a, b) in run(true).iter().zip(&run(false)) {
            assert_eq!(a.len(), b.len());
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3));
        }
    }
}
