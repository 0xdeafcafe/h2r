use crate::{audio, layers::*};
use anyhow::{Result, ensure};
use burn::tensor::backend::Backend;

pub(crate) struct Vocos<B: Backend> {
    embed: Conv<B>,
    norm: Norm<B>,
    blocks: Vec<ConvNext<B>>,
    final_norm: Norm<B>,
    head: Dense<B>,
}
impl<B: Backend> Vocos<B> {
    pub fn load(w: &Weights<B>) -> Result<Self> {
        Ok(Self {
            embed: w.conv("backbone.embed", 100, 512, 7, 1)?,
            norm: w.norm("backbone.norm")?,
            blocks: (0..8)
                .map(|i| ConvNext::load(w, &format!("backbone.convnext.{i}"), false))
                .collect::<Result<_>>()?,
            final_norm: w.norm("backbone.final_layer_norm")?,
            head: w.dense("head.out", 512, 1026)?,
        })
    }
    pub fn decode(&self, mel: Seq<B>) -> Result<Vec<f32>> {
        let mut h = self.norm.apply(self.embed.apply(mel));
        for layer in &self.blocks {
            h = layer.apply(h)
        }
        let values = self
            .head
            .apply(self.final_norm.apply(h))
            .into_data()
            .convert::<f32>()
            .into_vec::<f32>()
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        ensure!(
            values.iter().all(|v| v.is_finite()),
            "Vocos produced non-finite values"
        );
        let mut real = Vec::with_capacity(values.len() / 2);
        let mut imag = Vec::with_capacity(values.len() / 2);
        for frame in values.chunks_exact(1026) {
            for j in 0..513 {
                let mag = frame[j].exp().min(100.);
                let (s, c) = frame[j + 513].sin_cos();
                real.push(mag * c);
                imag.push(mag * s);
            }
        }
        Ok(audio::istft(&real, &imag, &audio::hann()))
    }
}
