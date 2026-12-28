//! A recorded line in another person's voice: kNN-VC (Baas, van Niekerk and
//! Kamper, 2023) on Burn. Every 20 ms of the line is swapped for the average
//! of the moments most like it in recordings of the other person, so the
//! words, the timing and the tune stay and the voice is theirs. Nothing is
//! taught. Nothing is fetched.
pub mod act;
pub mod audio;
pub mod bundle;
pub mod clear;
mod hear;
mod layers;
pub mod measure;
mod speak;
pub mod torch;

use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use burn::tensor::{Tensor, TensorData, backend::Backend};
use safetensors::SafeTensors;

/// Values for each 20 ms.
pub const WIDE: usize = 1_024;
/// The longest line, in seconds. What it takes grows with its square.
const LONGEST: usize = 30;

/// Rows of [`WIDE`] values, 20 ms each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows(pub Vec<f32>);

impl Rows {
    pub fn count(&self) -> usize {
        self.0.len() / WIDE
    }
}

pub struct Voice<B: Backend> {
    hear: hear::Hear<B>,
    speak: speak::Speak<B>,
    device: B::Device,
}

/// The `near` highest of a row of scores, the highest first.
fn highest(scores: &[f32], near: usize) -> Vec<usize> {
    let mut best: Vec<usize> = Vec::with_capacity(near + 1);
    for (i, s) in scores.iter().enumerate() {
        if best.len() == near && scores[best[near - 1]] >= *s {
            continue;
        }
        let at = best.partition_point(|b| scores[*b] >= *s);
        best.insert(at, i);
        best.truncate(near);
    }
    best
}

impl<B: Backend> Voice<B> {
    /// `file` is what [`bundle::make`] writes.
    pub fn load(file: &Path, device: B::Device) -> Result<Self> {
        let bytes = fs::read(file).with_context(|| format!("loading {}", file.display()))?;
        let w = layers::Weights::<B> {
            file: &SafeTensors::deserialize(&bytes)?,
            device: &device,
            under: "",
        };
        Ok(Self {
            hear: hear::Hear::load(&w)?,
            speak: speak::Speak::load(&w)?,
            device,
        })
    }

    /// What is said and who says it, for 16 kHz samples.
    pub fn hear(&self, samples: &[f32]) -> Result<Rows> {
        let rate = audio::RATE as usize;
        ensure!(
            (rate / 10..=rate * LONGEST).contains(&samples.len()),
            "expected 0.1 to {LONGEST} s of sound, got {:.1} s",
            samples.len() as f32 / rate as f32
        );
        numbers(self.hear.apply(samples, &self.device)).map(Rows)
    }

    /// Rows as sound, 320 samples each.
    pub fn speak(&self, rows: &Rows) -> Result<Vec<f32>> {
        ensure!(rows.count() > 0, "nothing to say");
        numbers(self.speak.apply(self.up(rows)))
    }

    /// For each row of `line`, the `near` rows of `pool` that point most the
    /// way it does, the nearest first.
    pub fn nearest(&self, line: &Rows, pool: &Rows, near: usize) -> Result<Vec<Vec<usize>>> {
        let count = pool.count();
        ensure!(
            (1..=count).contains(&near),
            "{near} moments of a voice of {count}"
        );
        let unit = |rows: &Rows| {
            let x = self.up(rows);
            let long = (x.clone() * x.clone()).sum_dim(1).sqrt();
            x / long.clamp_min(1e-8)
        };
        let scores = numbers(unit(line).matmul(unit(pool).transpose()))?;
        Ok(scores
            .chunks_exact(count)
            .map(|row| highest(row, near))
            .collect())
    }

    /// Each row of `line` as the average of the `near` rows of `pool` that
    /// point the way it does.
    pub fn swap(&self, line: &Rows, pool: &Rows, near: usize) -> Result<Rows> {
        Ok(average(pool, &self.nearest(line, pool, near)?))
    }

    fn up(&self, rows: &Rows) -> Tensor<B, 2> {
        let data = TensorData::new(rows.0.clone(), [rows.count(), WIDE]);
        Tensor::from_data(data, &self.device)
    }
}

/// The average of the rows of `pool` that each list names.
pub fn average(pool: &Rows, lists: &[Vec<usize>]) -> Rows {
    let row = |list: &Vec<usize>| {
        let one = |c| list.iter().map(|i| pool.0[i * WIDE + c]).sum::<f32>() / list.len() as f32;
        (0..WIDE).map(one).collect::<Vec<_>>()
    };
    Rows(lists.iter().flat_map(row).collect())
}

fn numbers<B: Backend, const N: usize>(x: Tensor<B, N>) -> Result<Vec<f32>> {
    let v = x.into_data().convert::<f32>().into_vec::<f32>();
    let v = v.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    ensure!(
        v.iter().all(|x| x.is_finite()),
        "the network gave no number"
    );
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_highest_come_first() {
        assert_eq!(highest(&[0.1, 0.9, 0.3, 0.9, 0.5], 3), [1, 3, 4]);
        assert_eq!(highest(&[1., 2.], 2), [1, 0]);
    }
}
