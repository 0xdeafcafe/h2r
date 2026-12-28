//! Conditional flow matching with F5's contiguous infill mask, by the recipe
//! F5 was taught with (README.md, "Train and reload"). Only residuals of a
//! low rank on every dense layer are differentiated. The base and Vocos stay
//! as they are.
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
use std::{
    collections::HashMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};

type Matrix<B> = Tensor<B, 2>;
/// The matrices of one step's gradients, in the order of the targets.
type Grads<B> = Vec<Matrix<<B as AutodiffBackend>::InnerBackend>>;

/// The longest a step's gradients may be together. Longer ones are scaled.
const LONGEST: f32 = 1.;
/// AdamW's decay of the weights.
const DECAY: f32 = 0.01;
/// The times the held-back lines are tried at.
const TRIED_AT: [f32; 4] = [0.15, 0.4, 0.65, 0.9];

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
    /// Where all that is needed to go on is kept every [`KEEP`] updates. A
    /// fit asked for with the same rows and numbers goes on from it.
    pub going: Option<&'a Path>,
    /// Stop to be heard after this many updates, before the first and after
    /// the last ([`Model::train_heard`]).
    pub every: Option<usize>,
    /// The rank of what is learnt on each layer.
    pub rank: usize,
    /// How many rows each update is made from.
    pub batch: usize,
    /// Rows that are never learnt from. The fit is tried on them every
    /// `check` updates, and what did best on them is what is kept.
    pub held: Option<&'a Path>,
    pub check: usize,
    /// How long it leaves the device alone after each row, as a share of
    /// the time the row took.
    pub rest: f32,
    /// Stop here and keep the place, to go on another time.
    pub until: Option<Instant>,
}

impl<'a> Fit<'a> {
    /// A fit with nothing held back and nothing heard.
    pub fn new(manifest: &'a Path, steps: usize, out: &'a Path) -> Self {
        Self {
            manifest,
            steps,
            lr: 1e-4,
            seed: 42,
            out,
            strict: false,
            going: None,
            every: None,
            rank: 32,
            batch: 4,
            held: None,
            check: 25,
            rest: 0.,
            until: None,
        }
    }
}

/// The rate of an update: up from nothing over the first tenth, then down to
/// nothing at the last, both in a straight line.
pub fn rate_at(step: usize, steps: usize, peak: f32) -> f32 {
    let warm = steps.div_ceil(10);
    if step <= warm {
        peak * step as f32 / warm as f32
    } else {
        peak * (steps + 1 - step) as f32 / (steps + 1 - warm) as f32
    }
}

/// How much of the average an update leaves in place: ema-pytorch's warm-up,
/// so that a short fit is not mostly the base.
fn kept_at(step: usize) -> f32 {
    (1. - (1. + step as f32).powf(-2. / 3.)).min(0.9999)
}

/// Whether a fit of `steps` that is heard every `every` updates is heard
/// after `step`.
pub fn heard_at(step: usize, steps: usize, every: Option<usize>) -> bool {
    every.is_some_and(|n| step == steps || step.is_multiple_of(n.max(1)))
}

/// How many updates a fit that is stopped can lose.
pub const KEEP: usize = 25;

/// What a fit has come to.
#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    /// The rows are read: how many are used, and why each other isn't.
    Read {
        clips: usize,
        left_out: &'a [String],
    },
    /// The updates begin after this many, which were made before. The probe
    /// is the loss on one row before any of them.
    Begin {
        after: usize,
        probe: f32,
    },
    Step {
        step: usize,
        loss: f32,
    },
    /// The loss on the held-back rows after this many updates, and whether
    /// it is the lowest so far.
    Held {
        step: usize,
        loss: f32,
        best: bool,
    },
    /// The same probe after the last.
    End {
        probe: f32,
    },
}

/// A number that is the same for the same bytes (FNV-1a).
pub fn mark(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What a fit was asked for, which one that goes on has to share.
fn asked(rows: &[u8], held: &[u8], fit: &Fit<'_>) -> String {
    format!(
        "rows {:016x}, held {:016x}, {} steps of {}, rate {}, rank {}, seed {}",
        mark(rows),
        mark(held),
        fit.steps,
        fit.batch,
        fit.lr,
        fit.rank,
        fit.seed
    )
}

/// The little-endian values of a matrix, which are all finite.
fn values<B: Backend>(x: Matrix<B>) -> Result<Vec<u8>> {
    let data = x
        .into_data()
        .convert::<f32>()
        .into_vec::<f32>()
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    ensure!(data.iter().all(|v| v.is_finite()), "non-finite adapter");
    Ok(data.into_iter().flat_map(f32::to_le_bytes).collect())
}

type Named = (String, Vec<usize>, Vec<u8>);

/// Writes `tensors` in place of what is at `path`, whole or not at all.
fn put(path: &Path, tensors: &[Named], meta: HashMap<String, String>) -> Result<()> {
    let views = tensors
        .iter()
        .map(|(name, shape, data)| {
            Ok((
                name.as_str(),
                TensorView::new(Dtype::F32, shape.clone(), data)?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let part = path.with_extension("writing");
    serialize_to_file(views, Some(meta), &part)?;
    fs::rename(&part, path).with_context(|| format!("writing {}", path.display()))
}

/// Where a fit is between two updates, beside its matrices.
#[derive(Debug, PartialEq)]
struct Place {
    step: usize,
    rng: u64,
    /// This epoch's order of the rows.
    order: Vec<usize>,
    /// The probe before the first update.
    probe: f32,
    /// The lowest loss on the held-back rows, and the update it was after.
    best: Option<(f32, usize)>,
}

impl Place {
    fn meta(&self, asked: &str) -> HashMap<String, String> {
        let order: Vec<_> = self.order.iter().map(usize::to_string).collect();
        HashMap::from([
            ("asked".into(), asked.into()),
            ("step".into(), self.step.to_string()),
            ("rng".into(), self.rng.to_string()),
            ("order".into(), order.join(" ")),
            ("probe".into(), self.probe.to_string()),
            (
                "best".into(),
                self.best
                    .map_or(String::new(), |(loss, step)| format!("{loss} {step}")),
            ),
        ])
    }

    /// The place `meta` tells, when it is of the fit `asked` over `rows` rows.
    fn of(meta: &HashMap<String, String>, asked: &str, rows: usize) -> Result<Self> {
        let get = |k: &str| meta.get(k).with_context(|| format!("{k} is missing"));
        let before = get("asked")?;
        ensure!(
            before == asked,
            "it was begun with other lines or numbers ({before}), and this is {asked}"
        );
        let order = get("order")?
            .split_whitespace()
            .map(str::parse)
            .collect::<std::result::Result<Vec<usize>, _>>()?;
        let mut all = order.clone();
        all.sort_unstable();
        ensure!(all.into_iter().eq(0..rows), "it is of other rows");
        Ok(Self {
            step: get("step")?.parse()?,
            rng: get("rng")?.parse()?,
            order,
            probe: get("probe")?.parse()?,
            best: match get("best")?.split_once(' ') {
                Some((loss, step)) => Some((loss.parse()?, step.parse()?)),
                None => None,
            },
        })
    }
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
    made_of(mel, rng, (start, length), t, drop_audio, drop_text)
}

/// The noise is drawn from `rng`. The rest is as given.
fn made_of(
    mel: &[f32],
    rng: &mut Rng,
    (start, length): (usize, usize),
    t: f32,
    drop_audio: bool,
    drop_text: bool,
) -> Example {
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

/// What AdamW keeps for a matrix, and the average of what it has been.
struct Adam<B: Backend> {
    m: Matrix<B>,
    v: Matrix<B>,
    average: Matrix<B>,
}
impl<B: Backend> Adam<B> {
    fn new(p: &Matrix<B>) -> Self {
        Self {
            m: p.zeros_like(),
            v: p.zeros_like(),
            average: p.clone(),
        }
    }
    fn update(&mut self, p: Matrix<B>, grad: Matrix<B>, step: usize, lr: f32) -> Matrix<B> {
        self.m = self.m.clone() * 0.9 + grad.clone() * 0.1;
        self.v = self.v.clone() * 0.999 + grad.clone() * grad * 0.001;
        let m = self.m.clone() / (1. - 0.9f32.powf(step as f32));
        let v = self.v.clone() / (1. - 0.999f32.powf(step as f32));
        let next = p * (1. - lr * DECAY) - m * lr / (v.sqrt() + 1e-8);
        let kept = kept_at(step);
        self.average = self.average.clone() * kept + next.clone() * (1. - kept);
        next
    }
}

/// How long all of `grads` are together.
fn length_of<B: Backend>(grads: &[Matrix<B>]) -> f32 {
    let squares = grads
        .iter()
        .map(|g| (g.clone() * g.clone()).sum())
        .collect::<Vec<_>>();
    Tensor::cat(squares, 0)
        .sum()
        .sqrt()
        .into_scalar()
        .elem::<f32>()
}

impl<B: Backend> Model<B> {
    /// Speak with the residuals in `path`, on whichever dense layers it has
    /// them for, in place of any there were. The safetensors file stores A
    /// as [rank,in] and B as [out,rank], alpha = rank.
    pub fn load_adapter(&mut self, path: &Path) -> Result<()> {
        let bytes = fs::read(path)?;
        let w = Weights::<B> {
            file: SafeTensors::deserialize(&bytes)?,
            device: &self.device,
        };
        let targets = self.dit.targets();
        let mut found = 0;
        let factors = targets
            .iter()
            .map(|(key, layer)| {
                let name = format!("{key}.lora_A.weight");
                let Ok(a) = w.file.tensor(&name) else {
                    return Ok(None);
                };
                let rank = *a.shape().first().context("A has no rank")?;
                let [i, o] = layer.w.dims();
                found += 2;
                Ok(Some([
                    w.get(&name, [rank, i])?.transpose(),
                    w.get(&format!("{key}.lora_B.weight"), [o, rank])?
                        .transpose(),
                ]))
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            found > 0 && w.file.len() == found,
            "{} holds {} matrices, and {found} are of layers this model has",
            path.display(),
            w.file.len()
        );
        for ((_, layer), pair) in targets.into_iter().zip(factors) {
            layer.lora = pair;
        }
        Ok(())
    }

    /// Speak as the base does again.
    pub fn drop_adapter(&mut self) {
        for (_, layer) in self.dit.targets() {
            layer.lora = None;
        }
    }

    pub(crate) fn save_adapter(&mut self, path: &Path, step: usize) -> Result<()> {
        let mut tensors = Vec::new();
        let mut rank = 0;
        for (key, layer) in self.dit.targets() {
            for (suffix, p) in ["A", "B"]
                .into_iter()
                .zip(layer.lora.as_ref().context("no adapter")?)
            {
                let x = p.clone().transpose();
                let shape = x.dims().to_vec();
                rank = shape[0].min(shape[1]);
                tensors.push((format!("{key}.lora_{suffix}.weight"), shape, values(x)?));
            }
        }
        let meta = HashMap::from([
            ("base".into(), "F5TTS_v1_Base".into()),
            ("rank".into(), rank.to_string()),
            ("alpha".into(), rank.to_string()),
            ("steps".into(), step.to_string()),
        ]);
        put(path, &tensors, meta)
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
        self.loss_of(clip, example(&clip.mel, rng))
    }

    /// The loss on rows that are not learnt from. The noise, the times and
    /// what is hidden are the same each time, so that two are comparable.
    fn tried_on(&self, held: &[Clip]) -> Result<f32> {
        let (mut sum, mut frames) = (0.0_f64, 0.0_f64);
        for (i, clip) in held.iter().enumerate() {
            let n = clip.mel.len() / 100;
            let hidden = (n * 17 / 20).max(1);
            for (j, t) in TRIED_AT.into_iter().enumerate() {
                let mut rng = Rng((i * TRIED_AT.len() + j) as u64 ^ 0x1e1d);
                let start = rng.next() as usize % (n - hidden + 1);
                let e = made_of(&clip.mel, &mut rng, (start, hidden), t, false, false);
                let loss = self.loss_of(clip, e).into_scalar().elem::<f32>();
                sum += f64::from(loss) * hidden as f64;
                frames += hidden as f64;
            }
        }
        let loss = (sum / frames) as f32;
        ensure!(loss.is_finite(), "non-finite loss on the held-back lines");
        Ok(loss)
    }

    fn loss_of(&self, clip: &Clip, e: Example) -> Tensor<B, 1> {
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
    /// Does `work` with the average of what is learnt so far, and keeps no
    /// gradients of it.
    fn resting<T>(
        &mut self,
        optim: &[Adam<B::InnerBackend>],
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let mut kept = Vec::new();
        for ((_, layer), pair) in self.dit.targets().into_iter().zip(optim.chunks_exact(2)) {
            let of = |i: usize| Matrix::from_inner(pair[i].average.clone());
            kept.push(layer.lora.replace([of(0), of(1)]));
        }
        let made = work(self);
        for ((_, layer), pair) in self.dit.targets().into_iter().zip(kept) {
            layer.lora = pair;
        }
        made
    }

    /// The gradients of a step's rows, each counted by the frames that are
    /// hidden in it, and the loss over all of them.
    fn grads(
        &mut self,
        rows: Vec<(&Clip, Example)>,
        rest: f32,
        step: usize,
    ) -> Result<(Grads<B>, f32)> {
        let frames: usize = rows.iter().map(|(_, e)| e.length).sum();
        let mut all: Grads<B> = Vec::new();
        let mut total = 0.;
        for (clip, e) in rows {
            let begun = Instant::now();
            let share = e.length as f32 / frames as f32;
            let loss = self.loss_of(clip, e) * share;
            let scalar = loss.clone().into_scalar().elem::<f32>();
            ensure!(scalar.is_finite(), "non-finite loss at step {step}");
            total += scalar;
            let mut grads = loss.backward();
            let first = all.is_empty();
            let mut at = 0;
            for (key, layer) in self.dit.targets() {
                for p in layer.lora.as_ref().context("no adapter")? {
                    let grad = p
                        .grad_remove(&mut grads)
                        .with_context(|| format!("missing gradient for {key}"))?;
                    if first {
                        all.push(grad);
                    } else {
                        all[at] = all[at].clone() + grad;
                    }
                    at += 1;
                }
            }
            // All of the row is done before the next is asked for, so that
            // the device is free in between.
            B::InnerBackend::sync(&all[0].device())
                .map_err(|e| anyhow::anyhow!("the device: {e:?}"))?;
            if rest > 0. {
                std::thread::sleep(begun.elapsed().mul_f32(rest).min(Duration::from_secs(20)));
            }
        }
        Ok((all, total))
    }

    /// Keeps the matrices of a fit, what Adam has for each, and its place.
    fn keep(
        &mut self,
        path: &Path,
        optim: &[Adam<B::InnerBackend>],
        place: &Place,
        asked: &str,
    ) -> Result<()> {
        let mut tensors = Vec::new();
        let mut states = optim.iter();
        for (key, layer) in self.dit.targets() {
            let pair = layer.lora.as_ref().context("no adapter")?;
            for (suffix, p) in ["A", "B"].into_iter().zip(pair) {
                let adam = states.next().context("no Adam state")?;
                let shape = p.dims().to_vec();
                for (kind, x) in [
                    ("p", p.clone().inner()),
                    ("m", adam.m.clone()),
                    ("v", adam.v.clone()),
                    ("e", adam.average.clone()),
                ] {
                    tensors.push((format!("{kind}.{key}.{suffix}"), shape.clone(), values(x)?));
                }
            }
        }
        put(path, &tensors, place.meta(asked))
    }

    /// Puts a fit back as [`Model::keep`] left it.
    fn go_on(
        &mut self,
        path: &Path,
        optim: &mut [Adam<B::InnerBackend>],
        asked: &str,
        rows: usize,
    ) -> Result<Place> {
        let bytes = fs::read(path)?;
        let (_, head) = SafeTensors::read_metadata(&bytes)?;
        let meta = head.metadata().as_ref().context("it tells no place")?;
        let place = Place::of(meta, asked, rows)?;
        let w = Weights::<B> {
            file: SafeTensors::deserialize(&bytes)?,
            device: &self.device,
        };
        let mut states = optim.iter_mut();
        for (key, layer) in self.dit.targets() {
            let pair = layer.lora.as_mut().context("no adapter")?;
            for (suffix, p) in ["A", "B"].into_iter().zip(pair) {
                let adam = states.next().context("no Adam state")?;
                let get = |kind: &str| w.get(&format!("{kind}.{key}.{suffix}"), p.dims());
                let (value, m, v, average) = (get("p")?, get("m")?, get("v")?, get("e")?);
                *adam = Adam {
                    m: m.inner(),
                    v: v.inner(),
                    average: average.inner(),
                };
                *p = value.require_grad();
            }
        }
        Ok(place)
    }

    /// A LoRA fit, from the start or on from where one was stopped
    /// ([`Fit::going`]). Each epoch shuffles all supplied rows without
    /// replacement.
    ///
    /// The answer is whether it is done. It is not when [`Fit::until`] came
    /// first, and nothing is at `out` then.
    pub fn train(&mut self, fit: &Fit<'_>, on: &mut dyn FnMut(Event<'_>)) -> Result<bool> {
        self.train_heard(fit, on, &mut |_, _| Ok(()))
    }

    /// [`Model::train`], which stops at each point [`Fit::every`] names and
    /// gives `point` the model and the updates it has had. A fit that goes
    /// on from a point does that point again: it may have been stopped in it.
    pub fn train_heard(
        &mut self,
        fit: &Fit<'_>,
        on: &mut dyn FnMut(Event<'_>),
        point: &mut dyn FnMut(&mut Self, usize) -> Result<()>,
    ) -> Result<bool> {
        let Fit {
            manifest,
            steps,
            lr,
            seed,
            out,
            strict,
            going,
            every,
            rank,
            batch,
            held,
            check,
            rest,
            until,
        } = *fit;
        ensure!(
            steps > 0 && lr.is_finite() && lr > 0.,
            "invalid steps or learning rate"
        );
        ensure!(
            (1..=256).contains(&rank) && batch > 0 && check > 0 && (0. ..=20.).contains(&rest),
            "invalid rank, rows a step, check or rest"
        );
        ensure!(
            until.is_none() || going.is_some(),
            "a fit that stops needs a place to go on from"
        );
        let (clips, left_out) = self.clips(manifest, strict)?;
        let tried = match held {
            Some(path) => self.clips(path, true).context("the held-back lines")?.0,
            None => Vec::new(),
        };
        on(Event::Read {
            clips: clips.len(),
            left_out: &left_out,
        });
        let mut rng = Rng(seed);
        let mut optim = Vec::new();
        for (_, layer) in self.dit.targets() {
            let [i, o] = layer.w.dims();
            let a = Matrix::<B>::from_data(
                TensorData::new(noise::normal(rng.next(), i * rank), [i, rank]),
                &self.device,
            ) / (i as f32).sqrt();
            let b = Matrix::<B>::zeros([rank, o], &self.device);
            optim.push(Adam::new(&a.clone().inner()));
            optim.push(Adam::new(&b.clone().inner()));
            layer.lora = Some([a.require_grad(), b.require_grad()]);
        }
        let held_rows = held.map(fs::read).transpose()?.unwrap_or_default();
        let asked = asked(&fs::read(manifest)?, &held_rows, fit);
        let probe = |m: &mut Self, optim: &[Adam<B::InnerBackend>]| {
            m.resting(optim, |m| {
                m.loss(&clips[0], &mut Rng(seed ^ 0xface))
                    .into_scalar()
                    .elem::<f32>()
            })
        };
        // What did best on the held-back rows, beside where it will go.
        let best_at = out.with_extension("best");
        let begun = match going.filter(|p| p.is_file()) {
            Some(path) => {
                let place = self
                    .go_on(path, &mut optim, &asked, clips.len())
                    .with_context(|| format!("can't go on from {}", path.display()))?;
                rng = Rng(place.rng);
                place
            }
            None => Place {
                step: 0,
                rng: rng.0,
                order: (0..clips.len()).collect(),
                probe: probe(self, &optim),
                best: None,
            },
        };
        let (after, before, mut order) = (begun.step, begun.probe, begun.order);
        let mut best = begun.best;
        on(Event::Begin {
            after,
            probe: before,
        });
        if after == 0 && !tried.is_empty() {
            // The base's own, which is not one to keep.
            let loss = self.resting(&optim, |m| m.tried_on(&tried))?;
            on(Event::Held {
                step: 0,
                loss,
                best: false,
            });
        }
        if heard_at(after, steps, every) {
            self.resting(&optim, |m| point(m, after))?;
        }
        for step in after + 1..=steps {
            let mut rows = Vec::with_capacity(batch);
            for drawn in (step - 1) * batch..step * batch {
                let index = drawn % clips.len();
                if index == 0 {
                    for i in (1..order.len()).rev() {
                        order.swap(i, rng.next() as usize % (i + 1));
                    }
                }
                let clip = &clips[order[index]];
                rows.push((clip, example(&clip.mel, &mut rng)));
            }
            let (grads, scalar) = self.grads(rows, rest, step)?;
            let long = length_of(&grads);
            if !long.is_finite() {
                let names = self
                    .dit
                    .targets()
                    .into_iter()
                    .flat_map(|(key, _)| [format!("{key} A"), format!("{key} B")]);
                let bad: Vec<_> = names
                    .zip(&grads)
                    .filter(|(_, g)| !length_of(&[(*g).clone()]).is_finite())
                    .map(|(name, _)| name)
                    .collect();
                bail!(
                    "non-finite gradients at step {step} in {} matrices, the last {:?}",
                    bad.len(),
                    bad.last()
                );
            }
            let scale = (LONGEST / (long + 1e-6)).min(1.);
            let now = rate_at(step, steps, lr);
            let mut states = optim.iter_mut().zip(grads);
            for (_, layer) in self.dit.targets() {
                for p in layer.lora.as_mut().context("no adapter")? {
                    let (adam, grad) = states.next().context("no Adam state")?;
                    let next = adam.update(p.clone().inner(), grad * scale, step, now);
                    *p = Matrix::<B>::from_inner(next).require_grad();
                }
            }
            on(Event::Step { step, loss: scalar });
            if !tried.is_empty() && (step % check == 0 || step == steps) {
                let loss = self.resting(&optim, |m| m.tried_on(&tried))?;
                let better = best.is_none_or(|(b, _)| loss < b);
                if better {
                    best = Some((loss, step));
                    self.resting(&optim, |m| m.save_adapter(&best_at, step))?;
                }
                on(Event::Held {
                    step,
                    loss,
                    best: better,
                });
            }
            let stop = step < steps && until.is_some_and(|t| Instant::now() >= t);
            if let Some(path) = going
                && (step % KEEP == 0 || step == steps || stop)
            {
                let place = Place {
                    step,
                    rng: rng.0,
                    order: order.clone(),
                    probe: before,
                    best,
                };
                self.keep(path, &optim, &place, &asked)?;
            }
            if stop {
                return Ok(false);
            }
            if heard_at(step, steps, every) {
                self.resting(&optim, |m| point(m, step))?;
            }
        }
        let probe = probe(self, &optim);
        ensure!(probe.is_finite(), "non-finite probe loss");
        match best {
            Some(_) => {
                fs::copy(&best_at, out)
                    .with_context(|| format!("keeping the best, {}", best_at.display()))?;
            }
            None => self.resting(&optim, |m| m.save_adapter(out, steps))?,
        }
        on(Event::End { probe });
        Ok(true)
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

    #[test]
    fn a_fit_goes_on_only_from_its_own_place() {
        let place = Place {
            step: 20,
            rng: u64::MAX - 3,
            order: vec![2, 0, 1],
            probe: 0.123_456_79,
            best: Some((0.25, 10)),
        };
        let fit = Fit::new(Path::new("a.jsonl"), 40, Path::new("b"));
        let same = asked(b"rows", b"held", &fit);
        let meta = place.meta(&same);
        assert_eq!(Place::of(&meta, &same, 3).unwrap(), place);
        let none = Place {
            best: None,
            ..place
        };
        assert_eq!(Place::of(&none.meta(&same), &same, 3).unwrap(), none);
        assert!(Place::of(&meta, &same, 4).is_err());
        for other in [
            asked(b"others", b"held", &fit),
            asked(b"rows", b"others", &fit),
            asked(b"rows", b"held", &Fit { steps: 41, ..fit }),
            asked(b"rows", b"held", &Fit { seed: 43, ..fit }),
            asked(b"rows", b"held", &Fit { lr: 2e-4, ..fit }),
            asked(b"rows", b"held", &Fit { rank: 8, ..fit }),
            asked(b"rows", b"held", &Fit { batch: 1, ..fit }),
        ] {
            let why = Place::of(&meta, &other, 3).unwrap_err().to_string();
            assert!(why.contains("other lines or numbers"), "{why}");
        }
    }

    #[test]
    fn the_rate_goes_up_then_down_and_the_average_follows_a_short_fit() {
        let at = |step| rate_at(step, 100, 1.);
        assert!((at(1) - 0.1).abs() < 1e-6 && (at(10) - 1.).abs() < 1e-6);
        assert!((1..10).all(|s| at(s) < at(s + 1)));
        assert!((10..100).all(|s| at(s) > at(s + 1)));
        assert!(at(100) > 0. && at(100) < 0.02);
        assert!(rate_at(1, 1, 1.) > 0.);
        assert!(kept_at(1) < 0.5 && kept_at(500) > 0.95 && kept_at(usize::MAX) <= 0.9999);
    }

    #[test]
    fn a_fit_is_heard_before_it_begins_along_the_way_and_at_its_end() {
        let at = |steps, every| {
            (0..=steps)
                .filter(|s| heard_at(*s, steps, every))
                .collect::<Vec<_>>()
        };
        assert_eq!(at(500, Some(200)), [0, 200, 400, 500]);
        assert_eq!(at(400, Some(200)), [0, 200, 400]);
        assert!(at(400, None).is_empty());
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
        assert!((length_of(&[g.clone(), g.clone()]) - 32f32.sqrt()).abs() < 1e-5);
        let p = p.inner();
        let next = Adam::new(&p)
            .update(p, g, 1, 0.1)
            .into_data()
            .into_vec::<f32>()
            .unwrap();
        // AdamW: a step of the rate down the gradient, and a thousandth off
        // every weight.
        for (got, want) in next.iter().zip([9.99, 1.898, -5.994]) {
            assert!((got - want).abs() < 1e-5, "{got} {want}");
        }
    }
}
