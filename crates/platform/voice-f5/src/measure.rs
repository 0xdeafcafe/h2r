//! What a recorded line is like, in numbers, and how good a line it is to
//! copy a voice from (README.md, "The line that is copied"). All of it is
//! plain arithmetic on the samples: nothing here listens.
use rustfft::{FftPlanner, num_complex::Complex32};

const RATE: f32 = 24_000.;
/// Samples within 0.2 dB of full scale.
const FULL: f32 = 0.977;
/// More of them than this, and a limiter or a clip has shaped the line.
pub const PRESSED_SHARE: f32 = 1e-4;
/// How long a line to copy is.
pub const LENGTHS_MS: std::ops::RangeInclusive<usize> = 4_000..=9_000;

/// How a line is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Calm,
    Even,
    Tense,
}

impl std::str::FromStr for Tone {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        match s {
            "calm" => Ok(Self::Calm),
            "even" => Ok(Self::Even),
            "tense" => Ok(Self::Tense),
            _ => Err(()),
        }
    }
}

/// The numbers of one line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    pub ms: usize,
    /// The share of its samples that are against full scale.
    pub full: f32,
    /// How far what is under 300 Hz is below the whole, in dB.
    pub low: f32,
    /// The middle pitch of what is voiced, in Hz. 0 when nothing is.
    pub pitch: f32,
}

/// What is under 300 Hz against the whole, in dB.
fn low_end(samples: &[f32]) -> f32 {
    const N: usize = 1024;
    let fft = FftPlanner::<f32>::new().plan_fft_forward(N);
    let window: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
        .collect();
    let edge = (300. * N as f32 / RATE).round() as usize;
    let (mut low, mut all) = (0.0_f64, 0.0_f64);
    let mut buf = vec![Complex32::default(); N];
    for frame in samples.windows(N).step_by(N / 2) {
        for ((b, x), w) in buf.iter_mut().zip(frame).zip(&window) {
            *b = Complex32::new(x * w, 0.);
        }
        fft.process(&mut buf);
        for (i, b) in buf.iter().enumerate().take(N / 2).skip(1) {
            let p = f64::from(b.norm_sqr());
            all += p;
            if i <= edge {
                low += p;
            }
        }
    }
    if low <= 0. || all <= 0. {
        return -120.;
    }
    (10. * (low / all).log10()) as f32
}

/// The pitch every 20 ms: the first strong peak of the autocorrelation of
/// 40 ms, at 4 kHz, from 100 to 400 Hz. 0 where there is none.
pub(crate) fn pitches(samples: &[f32]) -> Vec<f32> {
    const DOWN: usize = 6;
    let x: Vec<f32> = samples
        .windows(2 * DOWN)
        .step_by(DOWN)
        .map(|w| w.iter().sum::<f32>() / (2 * DOWN) as f32)
        .collect();
    let (short, long, span) = (9, 41, 160);
    let mut found = Vec::new();
    for at in x.windows(span + long + 1).step_by(80) {
        let here: f32 = at[..span].iter().map(|v| v * v).sum();
        if here / (span as f32) < 1e-4 {
            found.push(0.);
            continue;
        }
        let r: Vec<f32> = (0..=long)
            .map(|lag| {
                let there = &at[lag..lag + span];
                let e: f32 = there.iter().map(|v| v * v).sum();
                let c: f32 = at[..span].iter().zip(there).map(|(a, b)| a * b).sum();
                if e > 0. { c / (here * e).sqrt() } else { 0. }
            })
            .collect();
        let best = r[short..=long].iter().copied().fold(0., f32::max);
        if best < 0.6 {
            found.push(0.);
            continue;
        }
        let peak =
            (short + 1..long).find(|&i| r[i] > 0.9 * best && r[i] >= r[i - 1] && r[i] >= r[i + 1]);
        found.push(peak.map_or(0., |i| {
            let bend = r[i - 1] - 2. * r[i] + r[i + 1];
            let off = if bend < 0. {
                0.5 * (r[i - 1] - r[i + 1]) / bend
            } else {
                0.
            };
            RATE / DOWN as f32 / (i as f32 + off)
        }));
    }
    found
}

/// The middle pitch of what is voiced. 0 when nothing is.
fn pitch(samples: &[f32]) -> f32 {
    let mut found = pitches(samples);
    found.retain(|hz| *hz > 0.);
    found.sort_by(f32::total_cmp);
    found.get(found.len() / 2).copied().unwrap_or(0.)
}

impl Measure {
    pub fn of(samples: &[f32]) -> Self {
        let full = samples.iter().filter(|x| x.abs() >= FULL).count();
        Self {
            ms: (samples.len() as f32 / RATE * 1000.) as usize,
            full: full as f32 / samples.len().max(1) as f32,
            low: low_end(samples),
            pitch: pitch(samples),
        }
    }
}

/// The share of `all` that is under `x`.
fn place(x: f32, all: &[f32]) -> f32 {
    let under = all.iter().filter(|v| **v < x).count();
    under as f32 / all.len().saturating_sub(1).max(1) as f32
}

/// How good each line is to copy, 0 to 1, against the others of the same
/// voice, or why it is not one to copy. `sure` tells whether its words were
/// written for it. The low end counts for 0.4, as a copy has no more of it
/// than its line. How near the pitch is to that of `tone` counts for 0.43,
/// a length near 6 s for 0.1 and sure words for 0.07.
pub fn scores(lines: &[(Measure, bool)], tone: Tone) -> Vec<Result<f32, &'static str>> {
    let fit = |m: &Measure| {
        if !LENGTHS_MS.contains(&m.ms) {
            Err("not 4 to 9 s long")
        } else if m.full > PRESSED_SHARE {
            Err("against full scale")
        } else if m.pitch <= 0. {
            Err("no pitch in it")
        } else {
            Ok(())
        }
    };
    let good: Vec<_> = lines
        .iter()
        .map(|(m, _)| *m)
        .filter(|m| fit(m).is_ok())
        .collect();
    let lows: Vec<_> = good.iter().map(|m| m.low).collect();
    let pitches: Vec<_> = good.iter().map(|m| m.pitch).collect();
    let wanted = match tone {
        Tone::Calm => 0.2,
        Tone::Even => 0.5,
        Tone::Tense => 0.85,
    };
    lines
        .iter()
        .map(|(m, sure)| {
            fit(m)?;
            let near = 1. - (place(m.pitch, &pitches) - wanted).abs();
            let length = 1. - (m.ms as f32 - 6_000.).abs() / 3_000.;
            let sure = f32::from(u8::from(*sure));
            Ok(0.4 * place(m.low, &lows) + 0.43 * near + 0.1 * length + 0.07 * sure)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone_of(hz: f32, high: f32) -> Vec<f32> {
        (0..24_000)
            .map(|i| {
                let t = i as f32 / RATE * std::f32::consts::TAU;
                0.2 * (hz * t).sin() + high * (hz * 12. * t).sin()
            })
            .collect()
    }

    #[test]
    fn pitch_and_low_end_of_known_tones() {
        let m = Measure::of(&tone_of(200., 0.));
        assert_eq!(m.ms, 1_000);
        assert!((m.pitch - 200.).abs() < 3., "{m:?}");
        assert!(m.low > -0.5, "{m:?}");
        // As much again at 2.4 kHz leaves half the power in the low end.
        let bright = Measure::of(&tone_of(200., 0.2));
        assert!((bright.low + 3.).abs() < 0.3, "{bright:?}");
        assert_eq!(Measure::of(&[0.; 24_000]).pitch, 0.);
    }

    #[test]
    fn a_full_calm_line_is_copied_before_a_thin_or_pressed_one() {
        let line = |ms, full, low, pitch| {
            let m = Measure {
                ms,
                full,
                low,
                pitch,
            };
            (m, false)
        };
        let lines = [
            line(6_000, 0., -4., 190.),
            line(6_000, 0., -12., 190.),
            line(6_000, 0., -5., 260.),
            line(6_000, 1e-3, -3., 190.),
            line(2_000, 0., -3., 190.),
        ];
        let calm: Vec<_> = scores(&lines, Tone::Calm);
        let of = |s: &[Result<f32, &str>], i: usize| s[i].unwrap();
        assert!(of(&calm, 0) > of(&calm, 1), "{calm:?}");
        assert!(of(&calm, 0) > of(&calm, 2), "{calm:?}");
        assert_eq!(calm[3], Err("against full scale"));
        assert_eq!(calm[4], Err("not 4 to 9 s long"));
        let tense = scores(&lines, Tone::Tense);
        assert!(of(&tense, 2) > of(&tense, 0), "{tense:?}");
    }
}
