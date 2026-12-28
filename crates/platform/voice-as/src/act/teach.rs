//! Teaches a voice on lines of one person, by RVC's recipe and from its base:
//! the voice learns to make each line again from what is said and its tune,
//! and nine networks learn to tell the result from the recording. Where it is
//! is kept as it goes, and the same call goes on from there.
pub mod probe;

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    ops::Range,
    path::Path,
    time::{Duration, Instant},
};

use ::audio::resample::resample_clean;
use anyhow::{Context, Result, ensure};
use burn::tensor::{Int, Tensor, TensorData, backend::AutodiffBackend, backend::Backend};
use safetensors::{Dtype, SafeTensors, tensor::TensorView};

use super::{Ears, HOP, RATE, chance::Chance, clean, content, judge, make, middle, spectrum};
use crate::{audio, layers::Leaves, numbers};

/// Lines in a batch, and the frames of each that sound is made of.
const BATCH: usize = 4;
const PART: usize = 40;
/// The most frames of a line in a batch.
const MOST: usize = 360;
/// How much the mel counts beside the rest.
const MEL: f32 = 45.;
const RATE_AT_FIRST: f64 = 1e-4;
/// What the rate is multiplied with after each time through the lines.
const SLOWER: f64 = 0.999_875;
const BETAS: (f64, f64) = (0.8, 0.99);
const DECAY: f64 = 0.01;

/// A line ready to be learnt from.
struct Line {
    wave: Vec<f32>,
    /// Rows of 768, one for each 20 ms.
    said: Vec<f32>,
    hz: Vec<f32>,
    /// 0 for her, and 1 for her with no top ([`DARK`]).
    who: i32,
}
impl Line {
    fn frames(&self) -> usize {
        (self.wave.len() / HOP)
            .min(self.hz.len())
            .min(self.said.len() / content::WIDE * 2)
    }
}

/// A recording of a lower rate than this has no top. It is taught as a second
/// person, so that it tells how she speaks and not that she is muffled.
const DARK: u32 = 32_000;

type Named = BTreeMap<String, (Vec<usize>, Vec<f32>)>;

fn write(path: &Path, all: &Named, about: HashMap<String, String>) -> Result<()> {
    let bytes: Vec<(&String, &Vec<usize>, Vec<u8>)> = all
        .iter()
        .map(|(k, (shape, v))| (k, shape, v.iter().flat_map(|x| x.to_le_bytes()).collect()))
        .collect();
    let views = bytes
        .iter()
        .map(|(k, shape, b)| Ok((*k, TensorView::new(Dtype::F32, (*shape).clone(), b)?)))
        .collect::<Result<Vec<_>>>()?;
    let part = path.with_extension("writing");
    safetensors::serialize_to_file(views, Some(about), &part)?;
    fs::rename(&part, path).with_context(|| format!("writing {}", path.display()))
}

fn load(path: &Path) -> Result<(Named, HashMap<String, String>)> {
    let bytes = super::read(path)?;
    let (_, about) = SafeTensors::read_metadata(&bytes)?;
    let file = SafeTensors::deserialize(&bytes)?;
    let mut all = Named::new();
    for (name, t) in file.tensors() {
        ensure!(t.dtype() == Dtype::F32, "{name} is not of 32 bits");
        let v = t
            .data()
            .chunks_exact(4)
            .map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]));
        all.insert(name, (t.shape().to_vec(), v.collect()));
    }
    Ok((all, about.metadata().clone().unwrap_or_default()))
}

/// Hears each of `lines` and writes all that teaching needs of them to `out`.
/// It tells how many minutes they are.
pub fn lesson<B: Backend>(ears: &Ears<B>, lines: &[std::path::PathBuf], out: &Path) -> Result<f32> {
    let mut all = Named::new();
    let mut frames = 0;
    for (i, path) in lines.iter().enumerate() {
        let mut wave = clean(&audio::read_at(path, RATE)?, RATE);
        // As loud as each other, for the most part.
        let top = wave.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
        ensure!(top > 0., "{} is silent", path.display());
        wave.iter_mut().for_each(|x| *x *= 0.675 / top + 0.25);
        let heard = ears.hear(&resample_clean(&wave, RATE, audio::RATE))?;
        let line = Line {
            wave,
            said: heard.said,
            hz: heard.hz,
            who: i32::from(audio::rate(path)? < DARK),
        };
        frames += line.frames();
        let who = vec![line.who as f32];
        for (what, v) in [
            ("wave", line.wave),
            ("said", line.said),
            ("hz", line.hz),
            ("who", who),
        ] {
            all.insert(format!("{i:04}.{what}"), (vec![v.len()], v));
        }
    }
    write(out, &all, HashMap::new())?;
    Ok(frames as f32 / 6_000.)
}

fn lines(path: &Path) -> Result<Vec<Line>> {
    let (mut all, _) = load(path)?;
    let mut out = Vec::new();
    for i in 0.. {
        let mut take = |what: &str| all.remove(&format!("{i:04}.{what}")).map(|(_, v)| v);
        let (Some(wave), Some(said), Some(hz)) = (take("wave"), take("said"), take("hz")) else {
            break;
        };
        let who = take("who").map_or(0, |v| v[0] as i32);
        let line = Line {
            wave,
            said,
            hz,
            who,
        };
        if line.frames() > PART {
            out.push(line);
        }
    }
    ensure!(out.len() >= BATCH, "{} has too few lines", path.display());
    Ok(out)
}

/// What is taught, and what AdamW remembers of it.
struct Side<B: AutodiffBackend> {
    leaves: Leaves<B>,
    m: BTreeMap<String, Tensor<B::InnerBackend, 1>>,
    v: BTreeMap<String, Tensor<B::InnerBackend, 1>>,
}
impl<B: AutodiffBackend> Side<B> {
    /// `name` is what this side's tensors begin with in `all`.
    fn take(all: &mut Named, name: &str, device: &B::Device) -> Self {
        let up = |v: Vec<f32>| {
            let n = v.len();
            Tensor::<B::InnerBackend, 1>::from_data(TensorData::new(v, [n]), device)
        };
        let (mut leaves, mut m, mut v) = (Leaves::<B>::new(), BTreeMap::new(), BTreeMap::new());
        let own: Vec<String> = all
            .keys()
            .filter(|k| k.starts_with(name))
            .cloned()
            .collect();
        for key in own {
            let (shape, x) = all.remove(&key).expect("just listed");
            let short = key[name.len()..].to_string();
            let zero = || vec![0.0_f32; x.len()];
            let mut old = |what: &str| {
                all.remove(&format!("{what}{key}"))
                    .map_or_else(zero, |(_, v)| v)
            };
            m.insert(short.clone(), up(old("m.")));
            v.insert(short.clone(), up(old("v.")));
            leaves.insert(short, (shape, Tensor::from_inner(up(x)).require_grad()));
        }
        Self { leaves, m, v }
    }
    fn learn(&mut self, grads: &B::Gradients, step: usize, rate: f64) {
        let (one, two) = BETAS;
        let (first, second) = (1. - one.powi(step as i32), 1. - two.powi(step as i32));
        for (name, (_, leaf)) in &mut self.leaves {
            let Some(g) = leaf.grad(grads) else { continue };
            let (m, v) = (
                self.m.get_mut(name).expect("a side"),
                self.v.get_mut(name).expect("a side"),
            );
            *m = m.clone() * one + g.clone() * (1. - one);
            *v = v.clone() * two + g.clone() * g * (1. - two);
            let far = (v.clone() / second).sqrt() + 1e-9;
            let x = leaf.clone().inner() * (1. - rate * DECAY) - m.clone() / far * (rate / first);
            *leaf = Tensor::from_inner(x).require_grad();
        }
    }
    /// The weights as they are, to use and not to teach.
    fn now(&self) -> Leaves<B::InnerBackend> {
        self.leaves
            .iter()
            .map(|(k, (s, t))| (k.clone(), (s.clone(), t.clone().inner())))
            .collect()
    }
    /// The same weights with nothing of them followed.
    fn still(&self) -> Leaves<B> {
        self.leaves
            .iter()
            .map(|(k, (s, t))| (k.clone(), (s.clone(), t.clone().detach())))
            .collect()
    }
    fn put(&self, name: &str, past: bool, all: &mut Named) -> Result<()> {
        for (k, (shape, t)) in &self.leaves {
            all.insert(
                format!("{name}{k}"),
                (shape.clone(), numbers(t.clone().inner())?),
            );
            if past {
                let n = shape.iter().product();
                all.insert(
                    format!("m.{name}{k}"),
                    (vec![n], numbers(self.m[k].clone())?),
                );
                all.insert(
                    format!("v.{name}{k}"),
                    (vec![n], numbers(self.v[k].clone())?),
                );
            }
        }
        Ok(())
    }
}

/// What a batch is made of: for each line, which, and where it begins.
struct Batch {
    frames: usize,
    lines: Vec<(usize, usize)>,
}

/// One time through the lines: long ones come more often, and those in a
/// batch are about as long as each other. It is the same for the same seed.
fn round(frames: &[usize], seed: u64) -> Vec<Batch> {
    let mut chance = Chance(seed);
    let mut each: Vec<usize> = (0..frames.len())
        .flat_map(|i| std::iter::repeat_n(i, frames[i].div_ceil(MOST + 40)))
        .collect();
    chance.shuffle(&mut each);
    each.sort_by_key(|i| frames[*i]);
    each.chunks_mut(4 * BATCH).for_each(|c| chance.shuffle(c));
    let mut all: Vec<Batch> = each
        .chunks_exact(BATCH)
        .map(|c| {
            let n = c.iter().map(|i| frames[*i]).min().unwrap_or(0).min(MOST);
            // Two pitches to a row of what is said, so it begins at a row.
            let lines = c
                .iter()
                .map(|i| (*i, chance.below((frames[*i] - n) / 2 + 1) * 2));
            Batch {
                frames: n,
                lines: lines.collect(),
            }
        })
        .collect();
    chance.shuffle(&mut all);
    all
}

/// The losses of a step: the nine networks', then of the voice how badly it
/// passes, how unlike it is to them, its mel and how far the words are from
/// the recording.
pub const LOSSES: [&str; 5] = ["against", "fooled", "unlike", "mel", "apart"];

#[derive(Clone, Copy, Debug)]
pub struct Told {
    pub step: usize,
    pub losses: [f32; 5],
    pub took: Duration,
}

pub struct Plan<'a> {
    /// The voice to begin with, and what it is taught against
    /// ([`crate::bundle::base`]).
    pub base: &'a Path,
    pub lesson: &'a Path,
    /// Lines that are never taught, made in the same way as the lesson. The
    /// voice is scored on them at each [`Plan::keep`] ([`score`]).
    pub held: &'a Path,
    /// Stop when the score has not got better for so many of them.
    pub patience: usize,
    /// `held.tsv` has the scores, `going.safetensors` is where it is, and `voice-STEP.safetensors` what
    /// it was at each [`Plan::keep`].
    pub out: &'a Path,
    pub steps: usize,
    /// Steps from one voice that is kept to the next.
    pub keep: usize,
    /// Stop here and keep the place.
    pub until: Option<Instant>,
    /// How long the device is left alone after each step, as a share of it.
    pub rest: f32,
    pub seed: u64,
}

/// How far lines that were never taught are from her recordings when the
/// voice says them again from the words and the tune alone, as it does an
/// actor's: the mel loss of teaching. The noise is the same each time, so two
/// scores differ by the voice only.
fn score<B: Backend>(voice: &Leaves<B>, held: &[Line], device: &B::Device) -> Result<f32> {
    const MOST: usize = 600;
    let hears = spectrum::Judge::<B>::new(device);
    let (mut far, mut frames) = (0., 0.);
    for (i, line) in held.iter().enumerate() {
        let n = line.frames().min(MOST) / 2 * 2;
        let mut chance = Chance(i as u64 + 1);
        let up = |v: Vec<f32>, shape: [usize; 3]| {
            Tensor::<B, 3>::from_data(TensorData::new(v, shape), device)
        };
        let rows = (0..n).flat_map(|t| &line.said[t / 2 * content::WIDE..][..content::WIDE]);
        let tune: Vec<i32> = line.hz[..n].iter().map(|hz| make::step(*hz)).collect();
        let made = make::Make::load(voice, false)?.by(line.who as usize).say(
            up(rows.copied().collect(), [1, n, content::WIDE]),
            Tensor::from_data(TensorData::new(tune, [n]), device),
            up(chance.normal(n * make::WIDE), [1, make::WIDE, n]),
            up(
                make::sine(&line.hz[..n], &chance.normal(n * HOP)),
                [1, 1, n * HOP],
            ),
        );
        let real = up(line.wave[..n * HOP].to_vec(), [1, 1, n * HOP]);
        let mels = |x| hears.mels(hears.sizes(x));
        far += numbers((mels(real) - mels(made)).abs().mean())?[0] * MEL * n as f32;
        frames += n as f32;
    }
    Ok(far / frames)
}

/// The scores there are so far, by step.
fn scores(path: &Path) -> Vec<(usize, f32)> {
    let row = |row: &str| {
        let (step, score) = row.split_once('\t')?;
        Some((step.parse().ok()?, score.parse().ok()?))
    };
    let all = fs::read_to_string(path).unwrap_or_default();
    all.lines().filter_map(row).collect()
}
/// Whether the best of `scores` is `patience` or more scores ago.
fn done(scores: &[(usize, f32)], patience: usize) -> bool {
    let best = (0..scores.len()).min_by(|a, b| scores[*a].1.total_cmp(&scores[*b].1));
    best.is_some_and(|best| scores.len() - 1 - best >= patience)
}

/// Teaches until `plan.steps`, until the scores no longer get better, or until `on` answers false or the time is up.
/// It tells the last step made. The same plan goes on from there.
pub fn teach<B: AutodiffBackend>(
    plan: &Plan<'_>,
    device: &B::Device,
    on: &mut dyn FnMut(Told) -> bool,
) -> Result<usize> {
    let (held, lines) = (self::lines(plan.held)?, lines(plan.lesson)?);
    let frames: Vec<usize> = lines.iter().map(Line::frames).collect();
    let sizes: Vec<Vec<f32>> = lines.iter().map(|l| spectrum::sizes(&l.wave)).collect();
    fs::create_dir_all(plan.out)?;
    let marks = plan.out.join("held.tsv");
    let going = plan.out.join("going.safetensors");
    let asked = format!(
        "{} lines, {} frames, seed {}",
        lines.len(),
        frames.iter().sum::<usize>(),
        plan.seed
    );
    let (mut all, about) = load(if going.exists() { &going } else { plan.base })?;
    let mut step = 0;
    if going.exists() {
        let had = about.get("asked").context("not a place to go on from")?;
        ensure!(
            *had == asked,
            "it was begun with {had}, and this is {asked}"
        );
        step = about.get("step").context("no step")?.parse()?;
    } else {
        // Both of her begin as one person.
        let (shape, who) = all.get_mut("voice.emb_g.weight").context("no people")?;
        who.copy_within(..shape[1], shape[1]);
    }
    let mut voice = Side::<B>::take(&mut all, "voice.", device);
    let mut against = Side::<B>::take(&mut all, "against.", device);
    drop(all);
    let hears = spectrum::Judge::<B>::new(device);
    let mark = |step: usize, voice: &Side<B>| -> Result<bool> {
        let mut had = scores(&marks);
        if had.iter().all(|(s, _)| *s != step) {
            had.push((step, score(&voice.now(), &held, device)?));
            had.sort_by_key(|(s, _)| *s);
            let rows: Vec<String> = had.iter().map(|(s, x)| format!("{s}\t{x:.3}\n")).collect();
            fs::write(&marks, rows.concat())?;
        }
        Ok(done(&had, plan.patience))
    };
    mark(step, &voice)?;
    let keep = |step: usize, voice: &Side<B>, against: &Side<B>| -> Result<()> {
        if step.is_multiple_of(plan.keep) {
            let mut all = Named::new();
            voice.put("", false, &mut all)?;
            all.retain(|k, _| !k.starts_with("enc_q."));
            let said: Vec<f32> = lines.iter().flat_map(|l| &l.said).copied().collect();
            let hz: Vec<f32> = lines.iter().flat_map(|l| &l.hz).copied().collect();
            all.insert("hers.said".into(), (vec![said.len()], said));
            all.insert(
                "hers.middle".into(),
                (vec![1], vec![middle(&hz).unwrap_or(0.)]),
            );
            write(
                &plan.out.join(format!("voice-{step:06}.safetensors")),
                &all,
                HashMap::new(),
            )?;
        }
        let mut all = Named::new();
        voice.put("voice.", true, &mut all)?;
        against.put("against.", true, &mut all)?;
        let about = HashMap::from([
            ("asked".into(), asked.clone()),
            ("step".into(), step.to_string()),
        ]);
        write(&going, &all, about)
    };
    let mut batches = round(&frames, 0);
    let (many, mut now) = (batches.len(), usize::MAX);
    ensure!(many > 0, "too few lines to make a batch");
    while step < plan.steps {
        let began = Instant::now();
        if now != step / many {
            now = step / many;
            batches = round(
                &frames,
                plan.seed.wrapping_mul(1_000_003).wrapping_add(now as u64),
            );
        }
        let batch = &batches[step % many];
        let mut chance = Chance(plan.seed ^ (step as u64 + 1).wrapping_mul(0x2545_f491_4f6c_dd1d));
        let ready = Ready::new(&lines, &sizes, batch, &mut chance, device);
        let losses = one_step(
            &ready,
            &hears,
            &mut voice,
            &mut against,
            step + 1,
            RATE_AT_FIRST * SLOWER.powi(now as i32),
        )?;
        step += 1;
        let took = began.elapsed();
        let go = on(Told { step, losses, took }) && plan.until.is_none_or(|t| Instant::now() < t);
        let go = go && !(step.is_multiple_of(plan.keep) && mark(step, &voice)?);
        let last = !go || step == plan.steps;
        if last || step.is_multiple_of(plan.keep.min(100)) {
            keep(step, &voice, &against)?;
        }
        if !go {
            break;
        }
        if plan.rest > 0. {
            std::thread::sleep(took.mul_f32(plan.rest));
        }
    }
    Ok(step)
}

/// A batch on the device: all that a step takes.
struct Ready<B: Backend> {
    said: Tensor<B, 3>,
    tune: Tensor<B, 1, Int>,
    /// The spectrum of each line, and the sound and the sine of its part.
    real: Tensor<B, 3>,
    wave: Tensor<B, 3>,
    sine: Tensor<B, 3>,
    noise: Tensor<B, 3>,
    who: Tensor<B, 1, Int>,
    parts: Vec<Range<usize>>,
}
impl<B: Backend> Ready<B> {
    fn new(
        lines: &[Line],
        sizes: &[Vec<f32>],
        batch: &Batch,
        chance: &mut Chance,
        device: &B::Device,
    ) -> Self {
        let (b, n) = (batch.lines.len(), batch.frames);
        let parts: Vec<Range<usize>> = (0..b)
            .map(|_| {
                let from = chance.below(n - PART + 1);
                from..from + PART
            })
            .collect();
        let (mut said, mut tune, mut real, mut wave, mut sine) =
            (vec![], vec![], vec![], vec![], vec![]);
        for ((i, from), part) in batch.lines.iter().zip(&parts) {
            let line = &lines[*i];
            for t in *from..from + n {
                said.extend_from_slice(&line.said[t / 2 * content::WIDE..][..content::WIDE]);
                tune.push(make::step(line.hz[t]));
            }
            // By size and then by moment, as the convolutions take them.
            let rows = &sizes[*i][from * spectrum::SIZES..][..n * spectrum::SIZES];
            real.extend(
                (0..spectrum::SIZES)
                    .flat_map(|s| (0..n).map(move |t| rows[t * spectrum::SIZES + s])),
            );
            let at = from + part.start;
            wave.extend_from_slice(&line.wave[at * HOP..][..PART * HOP]);
            sine.extend(make::sine(
                &line.hz[at..at + PART],
                &chance.normal(PART * HOP),
            ));
        }
        let up = |v: Vec<f32>, shape: [usize; 3]| {
            Tensor::<B, 3>::from_data(TensorData::new(v, shape), device)
        };
        let who: Vec<i32> = batch.lines.iter().map(|(i, _)| lines[*i].who).collect();
        Self {
            who: Tensor::from_data(TensorData::new(who, [b]), device),
            said: up(said, [b, n, content::WIDE]),
            tune: Tensor::from_data(TensorData::new(tune, [b * n]), device),
            real: up(real, [b, spectrum::SIZES, n]),
            wave: up(wave, [b, 1, PART * HOP]),
            sine: up(sine, [b, 1, PART * HOP]),
            noise: up(chance.normal(b * make::WIDE * n), [b, make::WIDE, n]),
            parts,
        }
    }
    fn make(&self, voice: &Leaves<B>) -> Result<make::Taught<B>> {
        Ok(make::Make::load(voice, true)?.teach(
            self.who.clone(),
            self.said.clone(),
            self.tune.clone(),
            self.real.clone(),
            self.noise.clone(),
            self.sine.clone(),
            &self.parts,
        ))
    }
    fn mel(&self, hears: &spectrum::Judge<B>, sound: Tensor<B, 3>) -> Tensor<B, 1> {
        let part = |(i, r): (usize, &Range<usize>)| {
            self.real
                .clone()
                .narrow(0, i, 1)
                .narrow(2, r.start, r.len())
        };
        let real = Tensor::cat(self.parts.iter().enumerate().map(part).collect(), 0);
        (hears.mels(real) - hears.mels(hears.sizes(sound)))
            .abs()
            .mean()
            * MEL
    }
}

/// The nets that judge learn first, with nothing going back to the voice, and
/// then the voice against what they are by then.
fn one_step<B: AutodiffBackend>(
    ready: &Ready<B>,
    hears: &spectrum::Judge<B>,
    voice: &mut Side<B>,
    against: &mut Side<B>,
    step: usize,
    rate: f64,
) -> Result<[f32; 5]> {
    let made = ready.make(&voice.leaves)?;
    let judges = judge::Against::load(&against.leaves)?;
    let caught = judge::caught(
        &judges.apply(&ready.wave),
        &judges.apply(&made.sound.clone().detach()),
    );
    let first = caught.clone().detach();
    against.learn(&caught.backward(), step, rate);
    let judges = judge::Against::load(&against.still())?;
    let (theirs, ours) = (judges.apply(&ready.wave), judges.apply(&made.sound));
    let fooled = judge::fooled(&ours);
    let unlike = judge::unlike(&theirs, &ours);
    let mel = ready.mel(hears, made.sound);
    let told = Tensor::cat(
        vec![
            first,
            fooled.clone(),
            unlike.clone(),
            mel.clone(),
            made.apart.clone(),
        ]
        .into_iter()
        .map(Tensor::detach)
        .collect(),
        0,
    );
    let told = numbers(told)?;
    let whole = fooled + unlike + mel + made.apart;
    voice.learn(&whole.backward(), step, rate);
    Ok([told[0], told[1], told[2], told[3], told[4]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_has_every_line_and_never_runs_past_one() {
        let frames: Vec<usize> = (0..163).map(|i| 41 + i * 7).collect();
        let all = round(&frames, 5);
        let mut seen = std::collections::BTreeSet::new();
        for b in &all {
            assert!(b.lines.len() == BATCH && (PART + 1..=MOST).contains(&b.frames));
            for (i, from) in &b.lines {
                assert!(from + b.frames <= frames[*i] && from.is_multiple_of(2));
                seen.insert(*i);
            }
        }
        // What does not fill a batch waits for another round.
        assert!(seen.len() > 163 - BATCH);
        let again = round(&frames, 5);
        assert!(all.iter().zip(&again).all(|(a, b)| a.lines == b.lines));
    }

    #[test]
    fn it_stops_when_the_scores_get_no_better() {
        let of = |v: &[f32]| -> Vec<(usize, f32)> { v.iter().copied().enumerate().collect() };
        assert!(!done(&of(&[]), 2) && !done(&of(&[5., 4., 3.]), 2));
        assert!(!done(&of(&[5., 3., 4.]), 2) && done(&of(&[5., 3., 4., 3.5]), 2));
    }

    #[cfg(feature = "cpu")]
    #[test]
    fn what_is_learnt_goes_down_the_slope() {
        type B = burn::backend::Autodiff<burn::backend::NdArray>;
        let mut all = Named::from([("x.a".to_string(), (vec![2], vec![1., -2.]))]);
        let mut side = Side::<B>::take(&mut all, "x.", &Default::default());
        for step in 1..=200 {
            let x = side.leaves["a"].1.clone();
            side.learn(&(x.clone() * x).sum().backward(), step, 0.02);
        }
        let mut out = Named::new();
        side.put("x.", true, &mut out).unwrap();
        assert!(
            out["x.a"].1.iter().all(|x| x.abs() < 0.05),
            "{:?}",
            out["x.a"]
        );
        assert_eq!(out.len(), 3);
    }
}
