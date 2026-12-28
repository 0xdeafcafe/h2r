//! F5 v1 Base and Vocos use 24 kHz mono, a periodic 1024-sample Hann, and
//! 256-sample hops. Matrices here are contiguous and frame-major.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use rustfft::{FftPlanner, num_complex::Complex32};

const RATE: u32 = 24_000;
const FFT: usize = 1024;
const HOP: usize = 256;
const BINS: usize = FFT / 2 + 1;
const MELS: usize = 100;

pub fn read(path: &Path) -> Result<Vec<f32>> {
    let mut reader =
        WavReader::open(path).with_context(|| format!("reading {}", path.display()))?;
    let format = reader.spec();
    ensure!(
        format.channels == 1
            && format.sample_rate == RATE
            && format.sample_format == SampleFormat::Int
            && format.bits_per_sample == 16,
        "{} must be 24 kHz mono PCM16, got {format:?}",
        path.display()
    );
    ensure!(reader.duration() > 0, "{} has no samples", path.display());
    Ok(reader
        .samples::<i16>()
        .map(|x| x.map(|s| f32::from(s) / 32768.0))
        .collect::<hound::Result<_>>()?)
}

pub fn write(path: &Path, samples: &[f32]) -> Result<()> {
    ensure!(!samples.is_empty(), "empty waveform");
    ensure!(samples.iter().all(|x| x.is_finite()), "non-finite waveform");
    let mut writer = WavWriter::create(
        path,
        WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        },
    )
    .with_context(|| format!("writing {}", path.display()))?;
    for &x in samples {
        // A float-to-integer cast saturates at PCM16 limits.
        writer.write_sample((x * 32768.0).round() as i16)?;
    }
    writer.finalize()?;
    Ok(())
}

/// A line to copy as F5 readies one (`remove_silence_edges` and
/// `preprocess_ref_audio_text`): what is quieter than -42 dBFS goes from both
/// ends, 10 ms at a time, and 50 ms of silence is put after it.
pub fn edges(samples: &[f32]) -> Vec<f32> {
    const STEP: usize = RATE as usize / 100;
    let quiet = |part: &[f32]| {
        let power = part.iter().map(|x| x * x).sum::<f32>() / part.len().max(1) as f32;
        10. * power.max(1e-12).log10() < -42.
    };
    let from = samples.chunks(STEP).take_while(|c| quiet(c)).count() * STEP;
    let kept = samples.get(from..).unwrap_or(&[]);
    let after = kept.rchunks(STEP).take_while(|c| quiet(c)).count() * STEP;
    let mut out = kept[..kept.len().saturating_sub(after)].to_vec();
    if !out.is_empty() {
        out.extend([0.; RATE as usize / 20]);
    }
    out
}

// HTK frequencies, with unnormalized triangular weights on FFT magnitudes.
// Bin order preserves the accumulation order for each mel channel.
fn filters() -> Vec<Vec<(usize, f32)>> {
    let max_mel = 2595.0 * (1.0 + RATE as f32 / 2.0 / 700.0).log10();
    let hz: [f32; MELS + 2] = std::array::from_fn(|i| {
        let mel = max_mel * i as f32 / (MELS + 1) as f32;
        700.0 * (10.0_f32.powf(mel / 2595.0) - 1.0)
    });
    let mut filters = vec![Vec::new(); BINS];
    for (i, weights) in filters.iter_mut().enumerate() {
        let freq = i as f32 * RATE as f32 / FFT as f32;
        for m in 0..MELS {
            let (l, c, r) = (hz[m], hz[m + 1], hz[m + 2]);
            if freq >= l && freq <= r {
                let w = if freq <= c {
                    (freq - l) / (c - l)
                } else {
                    (r - freq) / (r - c)
                };
                weights.push((m, w));
            }
        }
    }
    filters
}

/// Log mel amplitudes, one row of 100 per hop including the frame at sample zero.
/// The caller applies any reference RMS adjustment before the transform.
pub fn mel(samples: &[f32]) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    let last = samples.len() - 1;
    let pad = FFT / 2;
    let mut padded = Vec::with_capacity(samples.len() + 2 * pad);
    padded.extend((1..=pad).rev().map(|i| samples[i.min(last)]));
    padded.extend_from_slice(samples);
    padded.extend((1..=pad).map(|i| samples[last.saturating_sub(i)]));
    // Swift Float.pi is rounded down (0x1.921fb4p1). The difference from
    // nearest rounding matters for bins close to the log floor.
    const PI: f32 = f32::from_bits(0x4049_0fda);
    let window: [f32; FFT] =
        std::array::from_fn(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / FFT as f32).cos());
    let bank = filters();
    let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT);
    let mut scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
    let mut buf = [Complex32::default(); FFT];
    let mut out = Vec::with_capacity((samples.len() / HOP + 1) * MELS);
    for frame in padded.windows(FFT).step_by(HOP) {
        for i in 0..FFT {
            buf[i] = Complex32::new(frame[i] * window[i], 0.0);
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        let mut row = [0.0_f32; MELS];
        for (bin, weights) in buf.iter().zip(&bank) {
            let mag = bin.norm();
            for &(channel, scale) in weights {
                row[channel] += mag * scale;
            }
        }
        out.extend(row.map(|x| x.max(1e-5).ln()));
    }
    out
}

/// The synthesis window is computed at full precision, independent of weight quantization.
pub fn hann() -> [f32; FFT] {
    std::array::from_fn(|i| {
        (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / FFT as f64).cos()) as f32
    })
}

/// Vocos "same" ISTFT. Each input row contains the 513 nonnegative-frequency
/// bins. The result has exactly 256 samples per row.
pub fn istft(real: &[f32], imag: &[f32], window: &[f32]) -> Vec<f32> {
    assert_eq!(real.len(), imag.len());
    assert_eq!(real.len() % BINS, 0);
    assert_eq!(window.len(), FFT);
    let frames = real.len() / BINS;
    let trim = (FFT - HOP) / 2;
    let mut y = vec![0.0; frames * HOP + 2 * trim];
    let mut envelope = vec![0.0; y.len()];
    let fft = FftPlanner::<f32>::new().plan_fft_inverse(FFT);
    let mut scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
    let mut buf = [Complex32::default(); FFT];
    // Reverse frame order adds overlapping terms in increasing window index.
    for t in (0..frames).rev() {
        let start = t * BINS;
        buf[0] = Complex32::new(real[start], 0.0);
        buf[FFT / 2] = Complex32::new(real[start + FFT / 2], 0.0);
        for k in 1..FFT / 2 {
            buf[k] = Complex32::new(real[start + k], imag[start + k]);
            buf[FFT - k] = buf[k].conj();
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        for i in 0..FFT {
            let pos = t * HOP + i;
            y[pos] += (buf[i].re / FFT as f32) * window[i];
            envelope[pos] += window[i] * window[i];
        }
    }
    (trim..trim + frames * HOP)
        .map(|i| y[i] / envelope[i].max(1e-8))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_has_a_centered_frame_and_log_floor() {
        let out = mel(&[0.0; 2 * HOP]);
        assert_eq!(out.len(), 3 * MELS);
        assert!(out.iter().all(|&v| v == 1e-5_f32.ln()));
    }

    #[test]
    fn a_line_to_copy_loses_its_silent_ends_and_gets_fifty_ms() {
        let mut line = vec![0.; 2_400];
        line.extend(vec![0.2; 4_800]);
        line.extend(vec![0.001; 3_600]);
        let kept = edges(&line);
        assert_eq!(kept.len(), 4_800 + 1_200);
        assert!(kept[..4_800].iter().all(|x| *x == 0.2));
        assert!(kept[4_800..].iter().all(|x| *x == 0.));
        assert!(edges(&[0.; 4_800]).is_empty());
    }

    #[test]
    fn centered_impulse_has_unit_magnitude_and_no_duplicated_edge() {
        let mut samples = [0.0; FFT];
        samples[0] = 1.0;
        let out = mel(&samples);
        let mut expected = [0.0_f32; MELS];
        for (m, w) in filters().into_iter().flatten() {
            expected[m] += w;
        }
        for m in 0..MELS {
            assert!((out[m] - expected[m].ln()).abs() < 1e-5);
            assert!((out[MELS + m] - (expected[m] * 0.5).ln()).abs() < 1e-5);
        }
        assert!(out[2 * MELS..].iter().all(|&v| v == 1e-5_f32.ln()));
    }

    #[test]
    fn overlap_add_reconstructs_constant_through_the_edges() {
        // The DFT of a periodic Hann has only DC and the two first harmonics.
        let mut re = vec![0.0; 5 * BINS];
        for frame in re.chunks_exact_mut(BINS) {
            frame[0] = FFT as f32 / 2.0;
            frame[1] = -(FFT as f32) / 4.0;
        }
        let y = istft(&re, &vec![0.0; re.len()], &hann());
        assert_eq!(y.len(), 5 * HOP);
        assert!(y.into_iter().all(|x| (x - 1.0).abs() < 1e-5));
    }

    #[test]
    fn quadrature_phase_and_same_length_crop() {
        let mut im = [0.0; BINS];
        im[1] = -(FFT as f32) / 2.0;
        let y = istft(&[0.0; BINS], &im, &[1.0; FFT]);
        assert_eq!(y.len(), HOP);
        // Cropping starts at 3/8 of the period.
        assert!((y[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        assert!(y[HOP / 2].abs() < 1e-5);
    }
}
