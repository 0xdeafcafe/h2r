//! The layers both networks are made of. Dense layers take
//! `[batch, frames, values]`, convolutions `[batch, values, frames]`.
use anyhow::{Context, Result, ensure};
use burn::tensor::{Tensor, TensorData, backend::Backend, module, ops::ConvOptions};
use safetensors::{Dtype, SafeTensors};

pub(crate) struct Weights<'a, B: Backend> {
    pub file: &'a SafeTensors<'a>,
    pub device: &'a B::Device,
}

impl<B: Backend> Weights<'_, B> {
    pub fn get<const N: usize>(&self, key: &str, shape: [usize; N]) -> Result<Tensor<B, N>> {
        let t = self.file.tensor(key).with_context(|| format!("no {key}"))?;
        ensure!(
            t.shape() == shape && t.dtype() == Dtype::F32,
            "{key}: expected {shape:?} of 32 bits, got {:?} of {:?}",
            t.shape(),
            t.dtype()
        );
        let v: Vec<f32> = t
            .data()
            .chunks_exact(4)
            .map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
            .collect();
        Ok(Tensor::from_data(TensorData::new(v, shape), self.device))
    }
    pub fn dense(&self, p: &str, from: usize, to: usize) -> Result<Dense<B>> {
        Ok(Dense {
            w: self.get(&format!("{p}.weight"), [to, from])?.transpose(),
            bias: self.get(&format!("{p}.bias"), [to])?.reshape([1, 1, to]),
        })
    }
    /// `shape` is out, in for each group, and the kernel.
    pub fn conv(&self, p: &str, shape: [usize; 3], how: ConvOptions<1>) -> Result<Conv<B>> {
        let bias = format!("{p}.bias");
        Ok(Conv {
            w: self.get(&format!("{p}.weight"), shape)?,
            bias: match self.file.tensor(&bias) {
                Ok(_) => Some(self.get(&bias, [shape[0]])?),
                Err(_) => None,
            },
            how,
        })
    }
    pub fn norm(&self, p: &str, n: usize) -> Result<Norm<B>> {
        Ok(Norm {
            w: self.get(&format!("{p}.weight"), [n])?.reshape([1, 1, n]),
            bias: self.get(&format!("{p}.bias"), [n])?.reshape([1, 1, n]),
        })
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
}
