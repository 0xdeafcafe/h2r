//! Per-utterance conditional flow matching with F5's contiguous infill mask.
//! Only rank-eight residuals are differentiated. Base weights and Vocos stay frozen.
use crate::{
    Model, Rope, audio,
    layers::{Seq, Weights},
    level, noise,
};
use anyhow::{Context, Result, bail, ensure};
use burn::tensor::{
    ElementConversion, Tensor, TensorData,
    backend::{AutodiffBackend, Backend},
};
use safetensors::{
    Dtype, SafeTensors,
    tensor::{TensorView, serialize_to_file},
};
use std::{collections::HashMap, fs, path::Path, time::Instant};

const RANK: usize = 8;
type Matrix<B> = Tensor<B, 2>;

struct Clip {
    mel: Vec<f32>,
    ids: Vec<i32>,
}

/// What a fit is made from, and where it goes.
#[derive(Clone, Copy, Debug)]
pub struct Fit<'a> {
    /// A JSONL training split, with `path` and `text` per row.
    pub manifest: &'a Path,
    pub steps: usize,
    pub lr: f32,
    pub seed: u64,
    pub out: &'a Path,
    /// A row that can't be used ends the fit. It is left out otherwise.
    pub strict: bool,
}

/// What a fit has come to.
#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    /// The rows are read: how many are used, and why each other isn't.
    Read {
        clips: usize,
        left_out: &'a [String],
    },
    Step {
        step: usize,
        loss: f32,
    },
}

// SplitMix64 supplies a separate seed for each draw of the Gaussian tensor.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        x ^ (x >> 31)
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 16777216.
    }
}

struct Example {
    state: Vec<f32>,
    cond: Vec<f32>,
    velocity: Vec<f32>,
    t: f32,
    start: usize,
    length: usize,
    drop_text: bool,
}

fn example(mel: &[f32], rng: &mut Rng) -> Example {
    let n = mel.len() / 100;
    let length = ((n as f32 * (0.7 + 0.3 * rng.unit())) as usize).clamp(1, n);
    let start = (rng.next() as usize) % (n - length + 1);
    let t = rng.unit();
    let drop_audio = rng.unit() < 0.3;
    let drop_text = rng.unit() < 0.2;
    let mut cond = mel.to_vec();
    if drop_audio || drop_text {
        cond.fill(0.);
    } else {
        cond[start * 100..(start + length) * 100].fill(0.);
    }
    let z = noise::normal(rng.next(), mel.len());
    let velocity = mel.iter().zip(&z).map(|(x, eps)| x - eps).collect();
    let state = mel
        .iter()
        .zip(z)
        .map(|(x, eps)| (1. - t) * eps + t * x)
        .collect();
    Example {
        state,
        cond,
        velocity,
        t,
        start,
        length,
        drop_text,
    }
}

fn infill_loss<B: Backend>(
    pred: Seq<B>,
    target: Seq<B>,
    start: usize,
    length: usize,
) -> Tensor<B, 1> {
    let e = (pred - target).narrow(1, start, length);
    (e.clone() * e).mean()
}

struct Adam<B: Backend> {
    m: Matrix<B>,
    v: Matrix<B>,
}
impl<B: Backend> Adam<B> {
    fn new(p: &Matrix<B>) -> Self {
        Self {
            m: p.zeros_like(),
            v: p.zeros_like(),
        }
    }
    fn update(&mut self, p: Matrix<B>, grad: Matrix<B>, step: usize, lr: f32) -> Matrix<B> {
        self.m = self.m.clone() * 0.9 + grad.clone() * 0.1;
        self.v = self.v.clone() * 0.999 + grad.clone() * grad * 0.001;
        let m = self.m.clone() / (1. - 0.9f32.powf(step as f32));
        let v = self.v.clone() / (1. - 0.999f32.powf(step as f32));
        p - m * lr / (v.sqrt() + 1e-8)
    }
}

impl<B: Backend> Model<B> {
    /// Apply the exact set of F5 v1 Base residuals produced by this trainer.
    /// The safetensors file stores A as [rank,in] and B as [out,rank], alpha = rank.
    pub fn load_adapter(&mut self, path: &Path) -> Result<()> {
        let bytes = fs::read(path)?;
        let w = Weights::<B> {
            file: SafeTensors::deserialize(&bytes)?,
            device: &self.device,
        };
        let targets = self.dit.targets();
        ensure!(
            w.file.len() == targets.len() * 2,
            "unexpected LoRA tensor count"
        );
        let factors = targets
            .iter()
            .map(|(key, layer)| {
                let [i, o] = layer.w.dims();
                Ok([
                    w.get(&format!("{key}.lora_A.weight"), [RANK, i])?
                        .transpose(),
                    w.get(&format!("{key}.lora_B.weight"), [o, RANK])?
                        .transpose(),
                ])
            })
            .collect::<Result<Vec<_>>>()?;
        for ((_, layer), pair) in targets.into_iter().zip(factors) {
            layer.lora = Some(pair);
        }
        Ok(())
    }

    /// Speak as the base does again.
    pub fn drop_adapter(&mut self) {
        for (_, layer) in self.dit.targets() {
            layer.lora = None;
        }
    }

    fn save_adapter(&mut self, path: &Path, step: usize) -> Result<()> {
        let mut tensors = Vec::new();
        for (key, layer) in self.dit.targets() {
            for (suffix, p) in ["A", "B"]
                .into_iter()
                .zip(layer.lora.as_ref().context("no adapter")?)
            {
                let x = p.clone().transpose();
                let shape = x.dims().to_vec();
                let data = x
                    .into_data()
                    .convert::<f32>()
                    .into_vec::<f32>()
                    .map_err(|e| anyhow::anyhow!("{e:?}"))?;
                ensure!(data.iter().all(|v| v.is_finite()), "non-finite adapter");
                let bytes: Vec<u8> = data.into_iter().flat_map(f32::to_le_bytes).collect();
                tensors.push((format!("{key}.lora_{suffix}.weight"), shape, bytes));
            }
        }
        let views = tensors
            .iter()
            .map(|(name, shape, data)| {
                Ok((
                    name.as_str(),
                    TensorView::new(Dtype::F32, shape.clone(), data)?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let meta = HashMap::from([
            ("base".into(), "F5TTS_v1_Base".into()),
            ("rank".into(), RANK.to_string()),
            ("alpha".into(), RANK.to_string()),
            ("steps".into(), step.to_string()),
        ]);
        serialize_to_file(views, Some(meta), path)?;
        Ok(())
    }

    fn clip(&self, dir: &Path, line: &str) -> Result<Clip> {
        let row: serde_json::Value = serde_json::from_str(line)?;
        let file = row["path"].as_str().context("missing path")?;
        let text = row["text"].as_str().context("missing text")?.trim();
        ensure!(!text.is_empty(), "empty text for {file}");
        let samples = audio::read(&dir.join(file))?;
        ensure!(
            (512..=24_000 * 20).contains(&samples.len()),
            "invalid duration for {file}"
        );
        let mel = audio::mel(&level(&samples).with_context(|| file.to_owned())?.0);
        let ids = self.vocab.encode(text).with_context(|| file.to_owned())?;
        ensure!(ids.len() <= mel.len() / 100, "too few frames for {file}");
        Ok(Clip { mel, ids })
    }

    /// The rows of the split that can be used, and why each other can't.
    fn clips(&self, path: &Path, strict: bool) -> Result<(Vec<Clip>, Vec<String>)> {
        let dir = path.parent().unwrap_or(Path::new("."));
        let mut clips = Vec::new();
        let mut left_out = Vec::new();
        for line in fs::read_to_string(path)?.lines() {
            match self.clip(dir, line) {
                Ok(clip) => clips.push(clip),
                Err(why) if strict => return Err(why),
                Err(why) => left_out.push(format!("{why:#}")),
            }
        }
        if let (true, Some(why)) = (clips.is_empty(), left_out.first()) {
            bail!(
                "none of the {} training clips can be used: {why}",
                left_out.len()
            );
        }
        ensure!(!clips.is_empty(), "no training clips");
        Ok((clips, left_out))
    }
    fn loss(&self, clip: &Clip, rng: &mut Rng) -> Tensor<B, 1> {
        let e = example(&clip.mel, rng);
        let n = clip.mel.len() / 100;
        let data = |v| Tensor::from_data(TensorData::new(v, [1, n, 100]), &self.device);
        let text = self.dit.text_features(&clip.ids, n, e.drop_text);
        let pred = self.dit.forward(
            data(e.state),
            data(e.cond),
            text,
            e.t,
            &Rope::new(n, &self.device),
        );
        infill_loss(pred, data(e.velocity), e.start, e.length)
    }
}

impl<B: AutodiffBackend> Model<B> {
    /// A fresh LoRA fit. Each epoch shuffles all supplied rows without replacement.
    pub fn train(&mut self, fit: &Fit<'_>, on: &mut dyn FnMut(Event<'_>)) -> Result<()> {
        let Fit {
            manifest,
            steps,
            lr,
            seed,
            out,
            strict,
        } = *fit;
        ensure!(
            steps > 0 && lr.is_finite() && lr > 0.,
            "invalid steps or learning rate"
        );
        let (clips, left_out) = self.clips(manifest, strict)?;
        on(Event::Read {
            clips: clips.len(),
            left_out: &left_out,
        });
        let mut rng = Rng(seed);
        let mut optim = Vec::new();
        for (_, layer) in self.dit.targets() {
            let [i, o] = layer.w.dims();
            let a = Matrix::<B>::from_data(
                TensorData::new(noise::normal(rng.next(), i * RANK), [i, RANK]),
                &self.device,
            ) / (i as f32).sqrt();
            let b = Matrix::<B>::zeros([RANK, o], &self.device);
            optim.push(Adam::new(&a.clone().inner()));
            optim.push(Adam::new(&b.clone().inner()));
            layer.lora = Some([a.require_grad(), b.require_grad()]);
        }
        let mut order: Vec<_> = (0..clips.len()).collect();
        let start = Instant::now();
        let probe = |m: &Self| {
            m.loss(&clips[0], &mut Rng(seed ^ 0xface))
                .into_scalar()
                .elem::<f32>()
        };
        let before = probe(self);
        eprintln!("clips={} initial_probe={before:.6}", clips.len());
        for step in 1..=steps {
            let index = (step - 1) % clips.len();
            if index == 0 {
                for i in (1..order.len()).rev() {
                    order.swap(i, rng.next() as usize % (i + 1));
                }
            }
            let loss = self.loss(&clips[order[index]], &mut rng);
            let scalar = loss.clone().into_scalar().elem::<f32>();
            ensure!(scalar.is_finite(), "non-finite loss at step {step}");
            let mut grads = loss.backward();
            let mut states = optim.iter_mut();
            for (key, layer) in self.dit.targets() {
                for p in layer.lora.as_mut().unwrap() {
                    let grad = p
                        .grad_remove(&mut grads)
                        .with_context(|| format!("missing gradient for {key}"))?;
                    let next = states
                        .next()
                        .unwrap()
                        .update(p.clone().inner(), grad, step, lr);
                    *p = Matrix::<B>::from_inner(next).require_grad();
                }
            }
            on(Event::Step { step, loss: scalar });
            if step == 1 || step % 10 == 0 || step == steps {
                eprintln!(
                    "step={step} loss={scalar:.6} seconds={:.2}",
                    start.elapsed().as_secs_f32()
                );
            }
        }
        let after = probe(self);
        ensure!(after.is_finite(), "non-finite probe loss");
        self.save_adapter(out, steps)?;
        eprintln!(
            "final_probe={after:.6} seconds={:.2}",
            start.elapsed().as_secs_f32()
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_path_and_contiguous_mask() {
        let mel = vec![2.; 10000];
        let mut rng = Rng(70);
        let mut conditioned = 0;
        let mut null = 0;
        for _ in 0..12 {
            let e = example(&mel, &mut rng);
            assert!((70..=100).contains(&e.length));
            assert!(e.start + e.length <= 100);
            let audio = e.cond.contains(&2.);
            if audio {
                conditioned += 1;
            }
            if e.drop_text {
                null += 1;
                assert!(!audio);
            }
            for (i, &x) in e.state.iter().enumerate() {
                assert!((x + (1. - e.t) * e.velocity[i] - 2.).abs() < 1e-5);
                let context = !(e.start..e.start + e.length).contains(&(i / 100));
                assert_eq!(e.cond[i], if audio && context { 2. } else { 0. });
            }
        }
        assert!(conditioned > 0 && null > 0);
    }

    #[cfg(feature = "cpu")]
    #[test]
    fn gradient_is_zero_outside_infill_and_adam_improves_fit() {
        use burn::backend::{Autodiff, NdArray};
        type Ad = Autodiff<NdArray>;
        let device = Default::default();
        let p = Tensor::<Ad, 2>::from_floats([[10.], [2.], [-6.]], &device).require_grad();
        let target = Tensor::zeros([1, 3, 1], &device);
        let loss = infill_loss(p.clone().reshape([1, 3, 1]), target, 1, 1);
        let g = p.grad(&loss.backward()).unwrap();
        assert_eq!(
            g.clone().into_data().into_vec::<f32>().unwrap(),
            [0., 4., 0.]
        );
        let p = p.inner();
        let next = Adam::new(&p)
            .update(p, g, 1, 0.1)
            .into_data()
            .into_vec::<f32>()
            .unwrap();
        assert!((next[1] - 1.9).abs() < 1e-5);
        assert_eq!((next[0], next[2]), (10., -6.));
    }
}
