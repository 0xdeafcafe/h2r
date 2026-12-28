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
            let (x, how) = whole(x, self.w.dims()[2], &self.how);
            return self.product(x, how);
        }
        module::conv1d(x, self.w.clone(), self.bias.clone(), self.how.clone())
    }
    /// The same as a convolution, for a layer that is taught. The slope of
    /// a convolution's kernel is slow to find in Burn: ten times as slow for
    /// what [`crate::act`] teaches against. Here each window of the sound is
    /// cut out by one plain convolution, and the rest is a product.
    fn product(&self, x: Tensor<B, 3>, mut how: ConvOptions<1>) -> Tensor<B, 3> {
        let groups = how.groups;
        let ([b, c, t], [to, from, k]) = (x.dims(), self.w.dims());
        let cut = Tensor::<B, 2>::eye(k, &x.device()).reshape([k, 1, k]);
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

/// `x` with its silent ends put on and what no window reaches taken off, for a
/// kernel `k` wide. The sound of the layer is the same and its slope is right:
/// Burn 0.20.1 gives the slope of a convolution's input at most one sample
/// past the last window, so with a stride over 2 it can come back short, and
/// a device then reads it shifted without a word.
fn whole<B: Backend>(
    x: Tensor<B, 3>,
    k: usize,
    how: &ConvOptions<1>,
) -> (Tensor<B, 3>, ConvOptions<1>) {
    let ([b, c, t], [by], [end]) = (x.dims(), how.stride, how.padding);
    let (all, window) = (t + 2 * end, how.dilation[0] * (k - 1) + 1);
    let past = (all - window) % by;
    if past < 2 {
        return (x, how.clone());
    }
    let none = Tensor::zeros([b, c, end], &x.device());
    let x = Tensor::cat(vec![none.clone(), x, none], 2).narrow(2, 0, all - past);
    let mut how = how.clone();
    how.padding = [0];
    (x, how)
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

    /// What teaching stands on. A layer's sound is a straight line in its
    /// input and in its kernel, so moving one value by one tells its slope.
    #[test]
    fn a_layer_s_slopes_are_what_moving_it_does() {
        type B = burn::backend::Autodiff<burn::backend::NdArray>;
        let device = Default::default();
        let some = |n: usize, by: f32| -> Vec<f32> {
            (0..n).map(|i| (i as f32 * by + 0.4).sin()).collect()
        };
        // The judges' strides and more, each with every number of samples
        // that can be left past the last window.
        for (by, k, d, end, groups) in [
            (1, 3, 5, 5, 1),
            (2, 4, 1, 1, 1),
            (3, 5, 1, 2, 1),
            (4, 9, 1, 4, 2),
            (5, 3, 1, 0, 2),
        ] {
            for t in 16..16 + by {
                let how = ConvOptions::new([by], [end], [d], groups);
                let shape = ([4, 2 / groups, k], [1, 2, t]);
                let up = |v: &[f32], shape: [usize; 3]| {
                    Tensor::<B, 3>::from_data(TensorData::new(v.to_vec(), shape), &device)
                        .require_grad()
                };
                let run = |w: &[f32], x: &[f32]| {
                    let (w, x) = (up(w, shape.0), up(x, shape.1));
                    let layer = Conv {
                        w: w.clone(),
                        bias: None,
                        how: how.clone(),
                        taught: true,
                    };
                    let y = layer.apply(x.clone());
                    let [_, _, n] = y.dims();
                    let sum = (y * up(&some(4 * n, 0.9), [1, 4, n])).sum();
                    (sum, w, x)
                };
                let (w, x) = (some(shape.0.iter().product(), 0.7), some(2 * t, 1.3));
                let (sum, w_at, x_at) = run(&w, &x);
                let slopes = sum.backward();
                let list =
                    |t: Tensor<burn::backend::NdArray, 3>| t.into_data().to_vec::<f32>().unwrap();
                let of = |w: &[f32], x: &[f32]| run(w, x).0.into_scalar();
                let at = of(&w, &x);
                let (dw, dx) = (w_at.grad(&slopes).unwrap(), x_at.grad(&slopes).unwrap());
                assert_eq!((dw.dims(), dx.dims()), shape, "stride {by}, {t} samples");
                for (i, slope) in list(dw).into_iter().enumerate() {
                    let mut w = w.clone();
                    w[i] += 1.;
                    let real = of(&w, &x) - at;
                    assert!(
                        (real - slope).abs() < 1e-3,
                        "kernel, stride {by}, {t} samples"
                    );
                }
                for (i, slope) in list(dx).into_iter().enumerate() {
                    let mut x = x.clone();
                    x[i] += 1.;
                    let real = of(&w, &x) - at;
                    assert!(
                        (real - slope).abs() < 1e-3,
                        "input, stride {by}, {t} samples"
                    );
                }
            }
        }
    }

    #[test]
    fn a_layer_is_the_same_when_it_is_taught() {
        type B = burn::backend::Autodiff<burn::backend::NdArray>;
        let device = Default::default();
        let some =
            |n: usize, by: f32| -> Vec<f32> { (0..n).map(|i| (i as f32 * by).sin()).collect() };
        // 6 values in to 9 out in 3 groups, 5 wide, every 4th, for `t` samples.
        let run = |taught: bool, t: usize| {
            let up = |v: Vec<f32>, shape: [usize; 3]| {
                Tensor::<B, 3>::from_data(TensorData::new(v, shape), &device).require_grad()
            };
            let (w, x) = (
                up(some(90, 0.7), [9, 2, 5]),
                up(some(12 * t, 1.3), [2, 6, t]),
            );
            let layer = Conv {
                w: w.clone(),
                bias: Some(Tensor::from_data(
                    TensorData::new(some(9, 2.), [9]),
                    &device,
                )),
                how: ConvOptions::new([4], [2], [1], 3),
                taught,
            };
            (layer.apply(x.clone()), w, x)
        };
        let same = |a: Tensor<burn::backend::NdArray, 3>, b: Tensor<burn::backend::NdArray, 3>| {
            assert_eq!(a.dims(), b.dims());
            let [a, b] = [a, b].map(|t| t.into_data().to_vec::<f32>().unwrap());
            assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-3));
        };
        // 21 samples end with the last window, 22 to 24 leave some past it.
        for t in 21..25 {
            same(run(true, t).0.inner(), run(false, t).0.inner());
        }
        // Burn 0.20.1 gives a grouped kernel a slope that is too wide, and stops,
        // where samples are left past the last window, so only 21 can be held to
        // it. The test above holds the others to what moving a value does.
        let slopes = |taught: bool| {
            let (y, w, x) = run(taught, 21);
            let slopes = (y.clone() * y).sum().backward();
            [w.grad(&slopes).unwrap(), x.grad(&slopes).unwrap()]
        };
        for (a, b) in slopes(true).into_iter().zip(slopes(false)) {
            same(a, b);
        }
    }
}
