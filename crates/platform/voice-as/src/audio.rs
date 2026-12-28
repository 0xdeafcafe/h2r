//! Sound in and out. Both networks work at 16 kHz.
use std::path::Path;

use anyhow::{Context, Result, ensure};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

pub const RATE: u32 = 16_000;

/// A WAV of any rate and any channels as 16 kHz in one.
pub fn read(path: &Path) -> Result<Vec<f32>> {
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
    Ok(at_rate(&one, spec.sample_rate, RATE))
}

pub fn write(path: &Path, samples: &[f32]) -> Result<()> {
    ensure!(samples.iter().all(|x| x.is_finite()), "not a sound");
    let spec = WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer =
        WavWriter::create(path, spec).with_context(|| format!("writing {}", path.display()))?;
    for x in samples {
        writer.write_sample((x * 32_767.).round() as i16)?;
    }
    Ok(writer.finalize()?)
}

/// From one rate to another: a windowed sinc that ends at 0.475 of the lower.
fn at_rate(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let step = f64::from(from) / f64::from(to);
    let cut = 0.475 * f64::from(from.min(to)) / f64::from(from);
    // 32 turns of the sinc on each side.
    let half = (16. / cut).ceil();
    (0..(x.len() as f64 / step) as usize)
        .map(|n| {
            let at = n as f64 * step;
            let (mut sum, mut all) = (0., 0.);
            for i in (at - half).ceil() as isize..=(at + half).floor() as isize {
                let d = i as f64 - at;
                let turn = std::f64::consts::TAU * cut * d;
                let sinc = if d == 0. { 1. } else { turn.sin() / turn };
                let w = sinc * (0.5 + 0.5 * (std::f64::consts::PI * d / half).cos());
                all += w;
                if let Some(v) = usize::try_from(i).ok().and_then(|i| x.get(i)) {
                    sum += w * f64::from(*v);
                }
            }
            (sum / all) as f32
        })
        .collect()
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
    fn a_tone_keeps_its_pitch_from_any_rate_and_one_too_high_goes() {
        for rate in [22_050_u32, 24_000, 44_100, 48_000] {
            let got = at_rate(&tone(1_000., rate as f32, rate as usize / 4), rate, RATE);
            let want = tone(1_000., 16_000., 4_000);
            for i in 200..3_700 {
                assert!((got[i] - want[i]).abs() < 5e-3, "{rate} {i}");
            }
            let high = at_rate(&tone(9_500., rate as f32, rate as usize / 4), rate, RATE);
            assert!(high[200..3_700].iter().all(|v| v.abs() < 5e-3), "{rate}");
        }
    }

    #[test]
    fn silence_round_a_sound_does_not_make_it_quieter() {
        let mut x = tone(500., 16_000., 16_000);
        let alone = loudness(&x);
        x.extend([0.; 16_000]);
        assert!((loudness(&x) / alone - 1.).abs() < 0.01);
    }
}
