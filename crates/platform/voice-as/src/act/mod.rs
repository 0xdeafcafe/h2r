//! A person acts a line and it comes out in the voice that was taught: RVC
//! version 2 on Burn, at 32 kHz. ContentVec tells what is said, RMVPE the
//! tune, and a voice taught on her lines makes the sound. [`Actor`] is what a
//! program uses. [`teach`] makes the voice.
mod chance;
mod content;
mod judge;
mod make;
mod pitch;
mod spectrum;
pub mod teach;

use std::{fs, path::Path};

use ::audio::resample::resample_clean;
use anyhow::{Context, Result, ensure};
use burn::tensor::{Tensor, TensorData, backend::Backend};
use safetensors::SafeTensors;

use crate::{audio, highest, layers::Weights, numbers};
use chance::Chance;

pub const RATE: u32 = 32_000;
/// Samples made for each pitch.
pub(crate) const HOP: usize = 320;
/// Samples at 16 kHz for each pitch. A row of what is said is two of them.
const TUNE: usize = 160;
/// The most said at once, in seconds, and how much is mirrored at each end.
const LONGEST: usize = 40;
const ENDS: usize = audio::RATE as usize / 2;
/// Her moments that are looked up for each one of the line.
const NEAR: usize = 8;
/// Where there is no pitch, how much of the lookup is kept.
const BREATH: f32 = 0.33;

/// What is said and how it is sung, for 16 kHz samples.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// Rows of 768 values, 20 ms each.
    pub said: Vec<f32>,
    /// The pitch in Hz every 10 ms, 0 for none.
    pub hz: Vec<f32>,
}

/// The two networks that listen. They are the same for every voice.
pub struct Ears<B: Backend> {
    content: content::Content<B>,
    pitch: pitch::Pitch<B>,
    device: B::Device,
}

fn read(file: &Path) -> Result<Vec<u8>> {
    fs::read(file).with_context(|| format!("loading {}", file.display()))
}

impl<B: Backend> Ears<B> {
    /// `file` is what [`crate::bundle::ears`] writes.
    pub fn load(file: &Path, device: B::Device) -> Result<Self> {
        let bytes = read(file)?;
        let w = Weights::<B> {
            file: &SafeTensors::deserialize(&bytes)?,
            device: &device,
            under: "",
        };
        Ok(Self {
            content: content::Content::load(&w)?,
            pitch: pitch::Pitch::load(&w)?,
            device,
        })
    }
    pub fn said(&self, samples: &[f32]) -> Result<Vec<f32>> {
        ensure!(samples.len() >= 400, "too short to say anything");
        numbers(self.content.apply(samples, &self.device))
    }
    pub fn hz(&self, samples: &[f32]) -> Result<Vec<f32>> {
        self.pitch.apply(samples, &self.device)
    }
    pub fn hear(&self, samples: &[f32]) -> Result<Heard> {
        Ok(Heard {
            said: self.said(samples)?,
            hz: self.hz(samples)?,
        })
    }
}

/// In what teaching begins from, the voice's names begin with this.
fn under(file: &SafeTensors) -> &'static str {
    let base = file.tensor("voice.emb_g.weight").is_ok();
    if base { "voice." } else { "" }
}

/// How a line is to be said.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    /// Semitones up. None brings the middle of the line's pitch to hers,
    /// which also takes away how high the line was acted.
    pub shift: Option<f32>,
    /// How much of what is heard is swapped for what is nearest in her lines,
    /// from 0 to 1.
    pub hers: f32,
    pub seed: u64,
}
impl Default for Ask {
    fn default() -> Self {
        Self {
            shift: None,
            hers: 0.5,
            seed: 0,
        }
    }
}

/// What it is doing. Whoever asked is told before each begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Hearing,
    Tune,
    Matching,
    Saying,
}
impl Stage {
    /// About how much is done when it begins, from 0 to 1.
    pub fn done(self) -> f32 {
        match self {
            Self::Hearing => 0.,
            Self::Tune => 0.2,
            Self::Matching => 0.5,
            Self::Saying => 0.6,
        }
    }
}

/// A taught voice that says what is acted.
pub struct Actor<B: Backend> {
    ears: Ears<B>,
    make: make::Make<B>,
    /// Rows of what she says in the lines she was taught from.
    hers: Vec<f32>,
    /// The middle of her pitch, in Hz.
    middle: f32,
    device: B::Device,
}

/// The middle of the pitches there are.
pub fn middle(hz: &[f32]) -> Option<f32> {
    let mut on: Vec<f32> = hz.iter().copied().filter(|x| *x > 0.).collect();
    on.sort_by(f32::total_cmp);
    on.get(on.len() / 2).copied()
}

/// Rumble below 48 Hz taken out, and the loudest no louder than 0.95.
fn clean(x: &[f32], rate: u32) -> Vec<f32> {
    let w = std::f64::consts::TAU * 48. / f64::from(rate);
    let (sin, cos) = w.sin_cos();
    let a = sin / std::f64::consts::SQRT_2;
    let b = (1. + cos) / 2.;
    let (mut x1, mut x2, mut y1, mut y2) = (0., 0., 0., 0.);
    let mut out: Vec<f32> = Vec::with_capacity(x.len());
    for x in x {
        let x = f64::from(*x);
        let y = (b * (x - 2. * x1 + x2) + 2. * cos * y1 - (1. - a) * y2) / (1. + a);
        (x2, x1, y2, y1) = (x1, x, y1, y);
        out.push(y as f32);
    }
    let top = out.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
    if top > 0.95 {
        out.iter_mut().for_each(|x| *x *= 0.95 / top);
    }
    out
}

/// Makes `out`, at 32 kHz, rise and fall as `line`, at 16 kHz, does.
fn follow(line: &[f32], out: &mut [f32]) {
    const PART: usize = audio::RATE as usize / 2;
    let level = |x: &[f32], part: usize, i: usize| {
        let near = &x[(i.saturating_sub(1) * part).min(x.len())..((i + 1) * part).min(x.len())];
        (near.iter().map(|x| x * x).sum::<f32>() / near.len().max(1) as f32).sqrt()
    };
    let count = line.len() / PART + 2;
    let by: Vec<f32> = (0..count)
        .map(|i| {
            (level(line, PART, i) / level(out, 2 * PART, i).max(1e-4))
                .clamp(0.05, 20.)
                .powf(0.75)
        })
        .collect();
    for (i, x) in out.iter_mut().enumerate() {
        let at = i as f32 / (2 * PART) as f32;
        let (one, part) = ((at as usize).min(count - 2), at.fract());
        *x *= by[one] * (1. - part) + by[one + 1] * part;
    }
}

impl<B: Backend> Actor<B> {
    /// `voice` is what [`teach`] writes, or the base, which is nobody's.
    pub fn load(ears: &Path, voice: &Path, device: B::Device) -> Result<Self> {
        let bytes = read(voice)?;
        let file = SafeTensors::deserialize(&bytes)?;
        let w = Weights::<B> {
            file: &file,
            device: &device,
            under: under(&file),
        };
        let row = |key: &str| -> Vec<f32> {
            let b = file.tensor(key).map(|t| t.data()).unwrap_or_default();
            b.chunks_exact(4)
                .map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
                .collect()
        };
        Ok(Self {
            ears: Ears::load(ears, device.clone())?,
            make: make::Make::load(&w, false)?,
            hers: row("hers.said"),
            middle: row("hers.middle").first().copied().unwrap_or(0.),
            device,
        })
    }

    /// `line`, 16 kHz samples, in the voice: twice as many at 32 kHz. `on`
    /// is told of each stage and stops it all by answering false, which gives
    /// None.
    pub fn say(
        &self,
        line: &[f32],
        ask: &Ask,
        on: &mut dyn FnMut(Stage) -> bool,
    ) -> Result<Option<Vec<f32>>> {
        let rate = audio::RATE as usize;
        ensure!(
            (rate / 5..=rate * LONGEST).contains(&line.len()),
            "expected 0.2 to {LONGEST} s of sound, got {:.1} s",
            line.len() as f32 / rate as f32
        );
        if !on(Stage::Hearing) {
            return Ok(None);
        }
        let line = clean(line, audio::RATE);
        let ends = |i: usize| line[pitch::mirrored(i as isize - ENDS as isize, line.len())];
        let wide: Vec<f32> = (0..line.len() + 2 * ENDS).map(ends).collect();
        let said = self.ears.said(&wide)?;
        if !on(Stage::Tune) {
            return Ok(None);
        }
        let mut hz = self.ears.hz(&wide)?;
        let shift = match (ask.shift, middle(&hz)) {
            (Some(by), _) => by,
            (None, Some(m)) if self.middle > 0. => 12. * (self.middle / m).log2(),
            _ => 0.,
        };
        hz.iter_mut().for_each(|x| *x *= (shift / 12.).exp2());
        if !on(Stage::Matching) {
            return Ok(None);
        }
        let near = self.nearer(&said, ask.hers)?;
        if !on(Stage::Saying) {
            return Ok(None);
        }
        let n = (wide.len() / TUNE).min(said.len() / content::WIDE * 2);
        hz.truncate(n);
        let mut rows = Vec::with_capacity(n * content::WIDE);
        for (i, hz) in hz.iter().enumerate() {
            let row = i / 2 * content::WIDE..(i / 2 + 1) * content::WIDE;
            let keep = if *hz > 0. { 1. } else { BREATH };
            let mix = |(a, b): (&f32, &f32)| a * keep + b * (1. - keep);
            rows.extend(near[row.clone()].iter().zip(&said[row]).map(mix));
        }
        let mut chance = Chance(ask.seed);
        let sine = make::sine(&hz, &chance.normal(n * HOP));
        let noise = chance.normal(n * make::WIDE);
        let up = |v: Vec<f32>, shape: [usize; 3]| {
            Tensor::<B, 3>::from_data(TensorData::new(v, shape), &self.device)
        };
        let steps: Vec<i32> = hz.iter().map(|x| make::step(*x)).collect();
        let sound = self.make.say(
            up(rows, [1, n, content::WIDE]),
            Tensor::from_data(TensorData::new(steps, [n]), &self.device),
            up(noise, [1, make::WIDE, n]),
            up(sine, [1, 1, n * HOP]),
        );
        let sound = numbers(sound)?;
        let mut out: Vec<f32> = sound
            .into_iter()
            .skip(2 * ENDS)
            .take(2 * line.len())
            .collect();
        out.resize(2 * line.len(), 0.);
        follow(&line, &mut out);
        let top = out.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
        if top > 0.99 {
            out.iter_mut().for_each(|x| *x *= 0.99 / top);
        }
        Ok(Some(out))
    }

    /// Each row moved towards the ones most like it in her lines.
    fn nearer(&self, said: &[f32], by: f32) -> Result<Vec<f32>> {
        const WIDE: usize = content::WIDE;
        if by <= 0. || self.hers.is_empty() {
            return Ok(said.to_vec());
        }
        let up = |v: &[f32]| {
            let data = TensorData::new(v.to_vec(), [v.len() / WIDE, WIDE]);
            Tensor::<B, 2>::from_data(data, &self.device)
        };
        let (a, b) = (up(said), up(&self.hers));
        let long = |x: &Tensor<B, 2>| (x.clone() * x.clone()).sum_dim(1);
        // Less the square of how far apart, so that the highest are nearest.
        let close = a.clone().matmul(b.clone().transpose()) * 2. - long(&a) - long(&b).transpose();
        let close = numbers(close)?;
        let mut out = Vec::with_capacity(said.len());
        for (row, own) in close
            .chunks_exact(self.hers.len() / WIDE)
            .zip(said.chunks_exact(WIDE))
        {
            let best = highest(row, NEAR.min(row.len()));
            let weights: Vec<f32> = best
                .iter()
                .map(|i| 1. / (-row[*i]).max(1e-3).powi(2))
                .collect();
            let all: f32 = weights.iter().sum();
            out.extend(own.iter().enumerate().map(|(c, own)| {
                let mix = best
                    .iter()
                    .zip(&weights)
                    .map(|(i, w)| self.hers[i * WIDE + c] * w);
                own * (1. - by) + mix.sum::<f32>() / all * by
            }));
        }
        Ok(out)
    }
}

/// A recording told by the voice's own ear and made again: the most the voice
/// can give, and a check of the weights. `voice` has to be one to teach from.
pub fn again<B: Backend>(ears: &Ears<B>, voice: &Path, samples: &[f32]) -> Result<Vec<f32>> {
    let bytes = read(voice)?;
    let file = SafeTensors::deserialize(&bytes)?;
    let w = Weights::<B> {
        file: &file,
        device: &ears.device,
        under: under(&file),
    };
    let make = make::Make::load(&w, true)?;
    let x = clean(samples, RATE);
    let hz = ears.hz(&resample_clean(&x, RATE, audio::RATE))?;
    let n = (x.len() / HOP).min(hz.len());
    let x = &x[..n * HOP];
    let mut chance = Chance(0);
    let noise = TensorData::new(vec![0.0_f32; n * make::WIDE], [1, make::WIDE, n]);
    let sine = TensorData::new(make::sine(&hz, &chance.normal(n * HOP)), [1, 1, n * HOP]);
    numbers(make.again(
        spectrum::on_device(&spectrum::sizes(x), &ears.device)?,
        Tensor::from_data(noise, &ears.device),
        Tensor::from_data(sine, &ears.device),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rumble_goes_and_a_voice_stays() {
        let tone = |hz: f32| -> Vec<f32> {
            (0..32_000)
                .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / 32_000.).sin())
                .collect()
        };
        let top = |x: &[f32]| x[16_000..].iter().fold(0.0_f32, |a, x| a.max(x.abs()));
        assert!(top(&clean(&tone(10.), RATE)) < 0.03);
        assert!((top(&clean(&tone(200.), RATE)) - 0.5).abs() < 0.01);
        // The loudest is where the sound starts, not where it has settled.
        let loud: Vec<f32> = tone(200.).iter().map(|x| x * 4.).collect();
        let whole = clean(&loud, RATE);
        let loudest = whole.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
        assert!((loudest - 0.95).abs() < 1e-3, "{loudest}");
        assert!(top(&whole) > 0.8, "{}", top(&whole));
    }

    #[test]
    fn a_take_gets_as_loud_as_the_line_at_each_part() {
        let mut line = vec![0.4; 32_000];
        line[16_000..].fill(0.1);
        let mut out = vec![0.2; 64_000];
        follow(&line, &mut out);
        assert!(
            out[8_000] > 2.5 * out[56_000],
            "{} {}",
            out[8_000],
            out[56_000]
        );
    }

    #[test]
    fn the_middle_leaves_out_what_has_no_pitch() {
        assert_eq!(middle(&[0., 100., 0., 300., 200.]), Some(200.));
        assert_eq!(middle(&[0., 0.]), None);
    }
}
