//! Linear-interpolation sample-rate conversion.
//!
//! Linear is what the mixer uses per voice: cheap, bounded, and good enough
//! for game audio where voices are pitch-shifted constantly anyway. It does
//! not band-limit, so large downsamples alias. [`resample_sinc`] is the
//! band-limited path, for clips converted once (Studio's `import.sound`).
//! [`resample_sinc_part`] is the same a part at a time.
//! [`resample_clean`] is for speech that is taught from: flat nearly to the top.

/// Reads the frame at fractional position `pos` (in frames) from interleaved
/// `src`, writing `channels` values to `out`. Positions past the end clamp to
/// the last frame.
#[inline]
pub fn lerp_frame(src: &[f32], channels: usize, pos: f64, out: &mut [f32]) {
    let frames = src.len() / channels;
    debug_assert!(frames > 0);
    let i = pos.floor() as usize;
    let t = (pos - i as f64) as f32;
    let a = i.min(frames - 1);
    let b = (i + 1).min(frames - 1);
    for c in 0..channels {
        let x = src[a * channels + c];
        let y = src[b * channels + c];
        out[c] = x + (y - x) * t;
    }
}

/// Resamples a whole interleaved clip from `from` Hz to `to` Hz.
pub fn resample_linear(src: &[f32], channels: usize, from: u32, to: u32) -> Vec<f32> {
    assert!(channels > 0 && from > 0 && to > 0);
    let frames = src.len() / channels;
    if frames == 0 || from == to {
        return src.to_vec();
    }
    let out_frames = (frames as u64 * to as u64 / from as u64) as usize;
    let step = from as f64 / to as f64;
    let mut out = vec![0.0; out_frames * channels];
    for (n, frame) in out.chunks_exact_mut(channels).enumerate() {
        lerp_frame(src, channels, n as f64 * step, frame);
    }
    out
}

/// Zero crossings of the sinc kernel on each side of the centre.
const SINC_WINGS: i64 = 16;

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        let a = std::f64::consts::PI * x;
        a.sin() / a
    }
}

/// Resamples a whole interleaved clip from `from` Hz to `to` Hz with a
/// Hann-windowed sinc, low-passed at the lower of the two rates' Nyquist,
/// so a downsample does not alias. Slow (about 32 taps per output
/// sample at the higher rate) and meant for clips converted once. Frames
/// outside the clip read as silence.
pub fn resample_sinc(src: &[f32], channels: usize, from: u32, to: u32) -> Vec<f32> {
    assert!(channels > 0 && from > 0 && to > 0);
    let frames = src.len() / channels;
    if frames == 0 || from == to {
        return src.to_vec();
    }
    let mut out = vec![0.0; sinc_frames(frames, from, to) * channels];
    sinc_part(src, channels, from, to, 0, &mut out);
    out
}

/// The frames [`resample_sinc`] makes of `frames` of them.
pub fn sinc_frames(frames: usize, from: u32, to: u32) -> usize {
    if from == to {
        return frames;
    }
    (frames as u64 * u64::from(to) / u64::from(from)) as usize
}

/// A part of what [`resample_sinc`] makes of all of `src`, the same to the
/// bit: its frames from `first`, as many as `out` holds, for a caller that
/// has not the time for all of it at once.
pub fn resample_sinc_part(
    src: &[f32],
    channels: usize,
    from: u32,
    to: u32,
    first: usize,
    out: &mut [f32],
) {
    assert!(channels > 0 && from > 0 && to > 0);
    if from == to {
        out.copy_from_slice(&src[first * channels..][..out.len()]);
    } else {
        sinc_part(src, channels, from, to, first, out);
    }
}

fn sinc_part(src: &[f32], channels: usize, from: u32, to: u32, first: usize, out: &mut [f32]) {
    let frames = src.len() / channels;
    let step = f64::from(from) / f64::from(to);
    // Cutoff as a fraction of the input rate's Nyquist: below 1 when going
    // down, which also widens the kernel in input frames.
    let cutoff = (f64::from(to) / f64::from(from)).min(1.0);
    let wing = SINC_WINGS as f64 / cutoff;
    for (n, frame) in out.chunks_exact_mut(channels).enumerate() {
        let pos = (first + n) as f64 * step;
        let lo = (pos - wing).ceil() as i64;
        let hi = (pos + wing).floor() as i64;
        let mut acc = [0.0f64; 2];
        let mut norm = 0.0;
        for k in lo..=hi {
            let d = k as f64 - pos;
            let w = cutoff * sinc(d * cutoff) * (0.5 + 0.5 * (std::f64::consts::PI * d / wing).cos());
            norm += w;
            if (0..frames as i64).contains(&k) {
                for (c, a) in acc.iter_mut().enumerate().take(channels) {
                    *a += w * f64::from(src[k as usize * channels + c]);
                }
            }
        }
        // Normalising by the kernel's own sum keeps a constant at its value.
        for (c, v) in frame.iter_mut().enumerate() {
            *v = (acc[c] / norm) as f32;
        }
    }
}

/// What [`resample_clean`] keeps whole and where it lets nothing through, as
/// shares of the lower rate's Nyquist.
const CLEAN_KEEP: f64 = 0.91;
const CLEAN_STOP: f64 = 1.0;
/// How far down what it lets nothing through is, in dB.
const CLEAN_DOWN: f64 = 80.0;

/// The zeroth modified Bessel function of the first kind, for the Kaiser
/// window.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Resamples a mono clip from `from` Hz to `to` Hz for speech that is taught
/// from or measured: whole up to 91% of the lower rate's band and nothing
/// from beyond it, 80 dB down. [`resample_sinc`] gives way sooner and folds a
/// little back. A Kaiser-windowed sinc in polyphase form. The clip is as long
/// as [`sinc_frames`] says, and what is outside it reads as silence.
pub fn resample_clean(src: &[f32], from: u32, to: u32) -> Vec<f32> {
    assert!(from > 0 && to > 0);
    if src.is_empty() || from == to {
        return src.to_vec();
    }
    let g = gcd(from as usize, to as usize);
    let (up, down) = (to as usize / g, from as usize / g);
    let low = (up as f64 / down as f64).min(1.0);
    // Kaiser's own formulas for the window and its length.
    let beta = 0.1102 * (CLEAN_DOWN - 8.7);
    let width = std::f64::consts::PI * (CLEAN_STOP - CLEAN_KEEP);
    let wing = (CLEAN_DOWN - 7.95) / (2.285 * width) / 2.0 / low;
    let cut = low * (CLEAN_KEEP + CLEAN_STOP) / 2.0;
    let side = wing.ceil() as usize;
    let taps = 2 * side;
    // One row for each place an output sample can have between two of `src`.
    let mut rows = vec![0.0f32; up * taps];
    for (phase, row) in rows.chunks_exact_mut(taps).enumerate() {
        let at = phase as f64 / up as f64;
        let whole: Vec<f64> = (0..taps)
            .map(|k| {
                let d = k as f64 + 1.0 - side as f64 - at;
                let edge = 1.0 - (d / wing).powi(2);
                if edge <= 0.0 { 0.0 } else { sinc(d * cut) * bessel(beta * edge.sqrt()) }
            })
            .collect();
        let sum: f64 = whole.iter().sum();
        for (r, w) in row.iter_mut().zip(whole) {
            *r = (w / sum) as f32;
        }
    }
    (0..sinc_frames(src.len(), from, to))
        .map(|n| {
            let (first, phase) = (n * down / up, n * down % up);
            let row = &rows[phase * taps..][..taps];
            // Row k is for the sample k + 1 - side after `first`.
            let skip = (side - 1).saturating_sub(first);
            let begin = first + skip + 1 - side;
            let part = src.get(begin..).unwrap_or(&[]);
            row[skip..].iter().zip(part).map(|(w, x)| w * x).sum()
        })
        .collect()
}

/// Streaming resampler: feed chunks, get converted chunks, with continuity
/// across chunk boundaries.
#[derive(Clone, Debug)]
pub struct LinearResampler {
    channels: usize,
    step: f64,
    /// Position of the next output frame relative to `carry`'s first frame.
    pos: f64,
    /// Unconsumed input frames kept between calls.
    carry: Vec<f32>,
}

impl LinearResampler {
    pub fn new(channels: usize, from: u32, to: u32) -> Self {
        assert!(channels > 0 && from > 0 && to > 0);
        Self { channels, step: from as f64 / to as f64, pos: 0.0, carry: Vec::new() }
    }

    /// Input frames per output frame (`from / to` at construction).
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Changes the conversion ratio (input frames per output frame) from the
    /// next output frame on, keeping the position: for a consumer that trims
    /// the rate a fraction of a percent to hold a buffer level.
    pub fn set_step(&mut self, step: f64) {
        assert!(step.is_finite() && step > 0.0);
        self.step = step;
    }

    /// Appends converted output for `input` to `out`. Output frames are only
    /// produced once the interpolation has both neighbours, so the last input
    /// frame is held back until the next call.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.carry.extend_from_slice(input);
        let ch = self.channels;
        let frames = self.carry.len() / ch;
        let mut frame = vec![0.0; ch];
        while frames > 0 && self.pos + 1.0 < frames as f64 {
            lerp_frame(&self.carry, ch, self.pos, &mut frame);
            out.extend_from_slice(&frame);
            self.pos += self.step;
        }
        let drop = (self.pos.floor() as usize).min(frames.saturating_sub(1));
        self.carry.drain(..drop * ch);
        self.pos -= drop as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(n: usize) -> Vec<f32> {
        (0..n).map(|i| i as f32).collect()
    }

    #[test]
    fn identity_rate_is_identity() {
        let s = ramp(10);
        assert_eq!(resample_linear(&s, 1, 48000, 48000), s);
    }

    #[test]
    fn upsample_2x_interpolates_midpoints() {
        let out = resample_linear(&ramp(4), 1, 1000, 2000);
        assert_eq!(out.len(), 8);
        assert_eq!(&out[..6], &[0.0, 0.5, 1.0, 1.5, 2.0, 2.5]);
        // The tail clamps to the last frame instead of reading out of range.
        assert_eq!(out[7], 3.0);
    }

    #[test]
    fn downsample_picks_every_other() {
        let out = resample_linear(&ramp(8), 1, 2000, 1000);
        assert_eq!(out, vec![0.0, 2.0, 4.0, 6.0]);
    }

    #[test]
    fn stereo_channels_stay_separate() {
        // L ramps up, R constant.
        let src = [0.0, 1.0, 2.0, 1.0, 4.0, 1.0];
        let out = resample_linear(&src, 2, 1, 2);
        assert_eq!(&out[..4], &[0.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn streaming_matches_whole_clip() {
        let src = ramp(100);
        let whole = resample_linear(&src, 1, 3, 5);
        let mut r = LinearResampler::new(1, 3, 5);
        let mut out = Vec::new();
        for chunk in src.chunks(7) {
            r.process(chunk, &mut out);
        }
        // Streaming holds the last frame back, so it is a prefix.
        assert!(out.len() + 2 >= whole.len());
        for (a, b) in out.iter().zip(&whole) {
            assert!((a - b).abs() < 1e-4, "{a} vs {b}");
        }
    }

    #[test]
    fn set_step_changes_the_ratio_without_a_jump() {
        let mut r = LinearResampler::new(1, 1, 1);
        let mut out = Vec::new();
        r.process(&ramp(100), &mut out);
        let before = out.len();
        r.set_step(1.01);
        r.process(&(100..1100).map(|i| i as f32).collect::<Vec<_>>(), &mut out);
        // A ramp stays a ramp: steps of 1, then 1.01, never a jump.
        for w in out.windows(2) {
            let d = w[1] - w[0];
            assert!((0.99..=1.02).contains(&d), "{d}");
        }
        // 1% faster: 1% fewer output frames for the next thousand.
        assert_eq!(before, 99, "the last frame is held back");
        assert_eq!(out.len() - before, 991);
    }

    #[test]
    fn sinc_keeps_a_constant_and_a_slow_sine() {
        let flat = resample_sinc(&[0.5; 400], 1, 48_000, 44_100);
        assert_eq!(flat.len(), 400 * 44_100 / 48_000);
        for &v in &flat[40..flat.len() - 40] {
            assert!((v - 0.5).abs() < 1e-3, "{v}");
        }
        // 440 Hz at 48 kHz, converted to 22.05 kHz: still 440 Hz.
        let sine: Vec<f32> = (0..4800)
            .map(|i| (i as f32 / 48_000.0 * 440.0 * std::f32::consts::TAU).sin())
            .collect();
        let down = resample_sinc(&sine, 1, 48_000, 22_050);
        for (n, &v) in down.iter().enumerate().skip(40).take(down.len() - 80) {
            let want = (n as f32 / 22_050.0 * 440.0 * std::f32::consts::TAU).sin();
            assert!((v - want).abs() < 0.02, "frame {n}: {v} vs {want}");
        }
    }

    /// Noise that is the same every time.
    fn noise(samples: usize) -> Vec<f32> {
        let mut seed = 9u32;
        (0..samples)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as f32 / u32::MAX as f32 * 2.0 - 1.0
            })
            .collect()
    }

    /// [`resample_sinc`] written out in one piece, as it has always been.
    fn sinc_in_one(src: &[f32], channels: usize, from: u32, to: u32) -> Vec<f32> {
        let frames = src.len() / channels;
        let out_frames = (frames as u64 * u64::from(to) / u64::from(from)) as usize;
        let step = f64::from(from) / f64::from(to);
        let cutoff = (f64::from(to) / f64::from(from)).min(1.0);
        let wing = 16.0 / cutoff;
        let mut out = vec![0.0; out_frames * channels];
        for (i, v) in out.iter_mut().enumerate() {
            let pos = (i / channels) as f64 * step;
            let (mut acc, mut norm) = (0.0, 0.0);
            for k in (pos - wing).ceil() as i64..=(pos + wing).floor() as i64 {
                let d = k as f64 - pos;
                let hann = 0.5 + 0.5 * (std::f64::consts::PI * d / wing).cos();
                let w = cutoff * sinc(d * cutoff) * hann;
                norm += w;
                if (0..frames as i64).contains(&k) {
                    acc += w * f64::from(src[k as usize * channels + i % channels]);
                }
            }
            *v = (acc / norm) as f32;
        }
        out
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|s| s.to_bits()).collect()
    }

    const RATES: [(u32, u32); 5] = [
        (48_000, 22_050),
        (22_050, 44_100),
        (44_100, 48_000),
        (105_946, 100_000),
        (8_000, 8_000),
    ];

    #[test]
    fn sinc_gives_what_it_did_to_the_bit() {
        for channels in [1, 2] {
            let src = noise(700 * channels);
            for (from, to) in RATES {
                let want = if from == to {
                    src.clone()
                } else {
                    sinc_in_one(&src, channels, from, to)
                };
                let got = resample_sinc(&src, channels, from, to);
                assert!(bits(&got) == bits(&want), "{channels} of {from} to {to} Hz");
                assert_eq!(got.len(), sinc_frames(700, from, to) * channels);
            }
        }
    }

    #[test]
    fn sinc_in_parts_is_the_whole_to_the_bit() {
        for channels in [1, 2] {
            let src = noise(700 * channels);
            for (from, to) in RATES {
                let whole = resample_sinc(&src, channels, from, to);
                for part in [1, 13, 256, 10_000] {
                    let mut out = vec![9.0; whole.len()];
                    for (i, out) in out.chunks_mut(part * channels).enumerate() {
                        resample_sinc_part(&src, channels, from, to, i * part, out);
                    }
                    assert!(bits(&out) == bits(&whole), "{from} to {to} Hz by {part}");
                }
            }
        }
    }

    #[test]
    fn sinc_removes_what_the_new_rate_cannot_hold() {
        // 15 kHz is above the Nyquist of a 22.05 kHz clip (11.025 kHz).
        let tone: Vec<f32> = (0..4800)
            .map(|i| (i as f32 / 48_000.0 * 15_000.0 * std::f32::consts::TAU).sin())
            .collect();
        let down = resample_sinc(&tone, 1, 48_000, 22_050);
        let peak = down[60..down.len() - 60].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.1, "aliased to {peak}");
    }

    #[test]
    fn sinc_keeps_stereo_channels_apart() {
        let src: Vec<f32> = (0..400).flat_map(|_| [0.25f32, -0.5]).collect();
        let out = resample_sinc(&src, 2, 22_050, 44_100);
        assert_eq!(out.len() / 2, 800);
        for f in out.chunks_exact(2).skip(40).take(720) {
            assert!((f[0] - 0.25).abs() < 1e-3 && (f[1] + 0.5).abs() < 1e-3, "{f:?}");
        }
    }

    /// How loud a tone of `hz` comes out, in dB, away from the clip's ends.
    fn clean_tone(hz: f64, from: u32, to: u32) -> f64 {
        let src: Vec<f32> = (0..from / 2)
            .map(|i| (std::f64::consts::TAU * hz * f64::from(i) / f64::from(from)).sin() as f32)
            .collect();
        let out = resample_clean(&src, from, to);
        assert_eq!(out.len(), to as usize / 2);
        let mid = &out[out.len() / 4..out.len() * 3 / 4];
        let power: f64 = mid.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / mid.len() as f64;
        10.0 * (power * 2.0).max(1e-30).log10()
    }

    #[test]
    fn clean_is_flat_to_nine_tenths_of_the_band() {
        for (from, to) in [(32_000, 24_000), (32_000, 16_000), (44_100, 24_000), (24_000, 32_000), (16_000, 44_100)] {
            let band = f64::from(from.min(to)) / 2.0;
            for tenth in [0.05, 0.3, 0.5, 0.7, 0.8, 0.85, 0.9] {
                let db = clean_tone(band * tenth, from, to);
                assert!(db.abs() < 0.5, "{from} to {to}, {tenth} of the band: {db:.2} dB");
            }
        }
    }

    #[test]
    fn clean_folds_nothing_back() {
        for (from, to) in [(32_000, 24_000), (32_000, 16_000), (44_100, 24_000)] {
            let band = f64::from(to) / 2.0;
            for past in [1.01, 1.05, 1.1, 1.2] {
                let db = clean_tone(band * past, from, to);
                assert!(db < -70.0, "{from} to {to}, {past} of the band: {db:.1} dB");
            }
        }
    }

    #[test]
    fn clean_keeps_time_and_level() {
        // A click stays where it was, and what is steady stays as it was.
        let mut src = vec![0.0; 3_200];
        src[1_600] = 1.0;
        let out = resample_clean(&src, 32_000, 24_000);
        let top = out.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(top, 1_200);
        let flat = resample_clean(&[0.5; 4_000], 32_000, 24_000);
        assert!(flat[500..2_500].iter().all(|x| (x - 0.5).abs() < 1e-5));
        assert!(resample_clean(&[], 32_000, 24_000).is_empty());
        assert_eq!(resample_clean(&[0.1, 0.2], 8_000, 8_000), [0.1, 0.2]);
        // Shorter than the filter is long.
        assert_eq!(resample_clean(&[0.1; 8], 32_000, 24_000).len(), 6);
    }
}
