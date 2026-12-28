//! Sound in and out. The networks that hear work at 16 kHz.
use std::path::Path;

use ::audio::resample::resample_clean;
use anyhow::{Context, Result, ensure};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

pub const RATE: u32 = 16_000;

/// A WAV of any rate and any channels as 16 kHz in one.
pub fn read(path: &Path) -> Result<Vec<f32>> {
    read_at(path, RATE)
}

/// A WAV of any rate and any channels as `rate` in one.
pub fn read_at(path: &Path, rate: u32) -> Result<Vec<f32>> {
    let of = || format!("reading {}", path.display());
    let mut reader = WavReader::open(path).with_context(of)?;
    let spec = reader.spec();
    let all: Vec<f32> = match spec.sample_format {
        SampleFormat::Float => reader.samples().collect::<hound::Result<_>>(),
        SampleFormat::Int => {
            let full = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            let whole = reader.samples::<i32>();
            whole.map(|x| x.map(|x| x as f32 / full)).collect()
        }
    }
    .with_context(of)?;
    let ways = usize::from(spec.channels.max(1));
    let one: Vec<f32> = all
        .chunks_exact(ways)
        .map(|c| c.iter().sum::<f32>() / ways as f32)
        .collect();
    ensure!(!one.is_empty(), "{} has no samples", path.display());
    Ok(resample_clean(&one, spec.sample_rate, rate))
}

/// Samples in a second of a WAV as it is.
pub fn rate(path: &Path) -> Result<u32> {
    let reader = WavReader::open(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(reader.spec().sample_rate)
}

pub fn write(path: &Path, samples: &[f32]) -> Result<()> {
    write_at(path, samples, RATE)
}

pub fn write_at(path: &Path, samples: &[f32], rate: u32) -> Result<()> {
    ensure!(samples.iter().all(|x| x.is_finite()), "not a sound");
    let spec = WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer =
        WavWriter::create(path, spec).with_context(|| format!("writing {}", path.display()))?;
    for x in samples {
        writer.write_sample((x.clamp(-1., 1.) * 32_767.).round() as i16)?;
    }
    Ok(writer.finalize()?)
}

/// The loudness of what sounds: the RMS of the 20 ms parts within 30 dB of
/// the loudest.
pub fn loudness(x: &[f32]) -> f32 {
    let parts: Vec<f32> = x
        .chunks(RATE as usize / 50)
        .map(|c| c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32)
        .collect();
    let top = parts.iter().copied().fold(0., f32::max);
    let on: Vec<f32> = parts.into_iter().filter(|p| *p > top * 1e-3).collect();
    (on.iter().sum::<f32>() / on.len().max(1) as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: f32, n: usize) -> Vec<f32> {
        let turn = std::f32::consts::TAU * hz / rate;
        (0..n).map(|i| 0.5 * (turn * i as f32).sin()).collect()
    }

    #[test]
    fn silence_round_a_sound_does_not_make_it_quieter() {
        let mut x = tone(500., 16_000., 16_000);
        let alone = loudness(&x);
        x.extend([0.; 16_000]);
        assert!((loudness(&x) / alone - 1.).abs() < 0.01);
    }
}
