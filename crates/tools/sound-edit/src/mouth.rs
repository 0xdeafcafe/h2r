//! A line's audio as mouth shapes over time
//! (docs/tools/anim-edit/animation-documents.md, "The mouth"): what a
//! listener could tell a mouth is doing, which is not every sound. It is
//! our own method and a start for a hand to finish.
//!
//! [`lipsync::auto`] says how loud each tick is and whether it is a vowel,
//! a hiss or the shut mouth before a burst. A vowel's shape is in its first
//! two resonances: the jaw's height moves the lower, and the tongue and the
//! lips the higher. They are read off a smooth curve through the tick's
//! spectrum (linear prediction), so a voice's own pitch does not matter.
//!
//! | Heard | Shape |
//! |---|---|
//! | a vowel with a high first resonance ("ah") | `open` |
//! | a low first and a high second ("ee") | `wide` |
//! | a low first and a low second ("oo") | `round` |
//! | an even hiss ("f", "th") | `teeth` |
//! | a hiss that is all high ("s") | `wide`, a little |
//! | the silent tick before a voice starts ("p", "b", "m") | `closed` |

use std::f64::consts::{PI, TAU};

use key_curves::mouth::{MouthKeys, Shape};
use key_curves::{Curve, Keyed};

use crate::Wave;
use crate::fft::{Fft, hann, powers};
use crate::lipsync::{self, AutoOptions, Class, HZ};

/// How [`hear`] draws the shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Loudness to how far a vowel goes, 0 to 4.
    pub gain: f32,
    /// How much of the last tick each tick keeps, 0 to 0.95. Lips that
    /// press or bite do it at once.
    pub smoothing: f32,
    /// How far, of 1, the lines between keys may pass from a tick.
    pub tolerance: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            gain: 1.0,
            smoothing: 0.3,
            tolerance: 0.05,
        }
    }
}

/// What a line's mouth does.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub keys: MouthKeys,
    /// What each tick sounds like.
    pub classes: Vec<Class>,
    /// "shapes", or "energy" for audio with too little in it to tell
    /// shapes: `open` alone, by loudness.
    pub method: &'static str,
}

/// A shape that never shows this much is left out.
const SHOWS: f64 = 0.05;

/// The shapes of `ticks` ticks of `wave`; past its end is silence.
pub fn hear(wave: &Wave, ticks: usize, how: &Options) -> Result<Heard, String> {
    if !(0.0..=1.0).contains(&how.tolerance) {
        return Err(format!("tolerance: {} is not within 0..=1", how.tolerance));
    }
    let listen = |smoothing: f32| {
        let auto = AutoOptions {
            gain: how.gain,
            smoothing,
            phonemes: true,
        };
        lipsync::auto(wave, ticks, &auto)
    };
    // Smoothed as it is asked, which also says whether that can be.
    let smooth = listen(how.smoothing)?;
    if smooth.method != "phonemes" {
        let keys = MouthKeys::from_bytes(&smooth.curve, how.tolerance);
        return Ok(Heard {
            keys: keys.map_err(|e| e.to_string())?,
            classes: smooth.classes,
            method: "energy",
        });
    }
    let raw = listen(0.0)?;
    let ear = Ear::new(wave.rate);
    let mut drawn = [const { Vec::<f64>::new() }; 5];
    let mut last = [0.0; 5];
    for (tick, class) in raw.classes.iter().enumerate() {
        let loud = f64::from(raw.curve[tick]) / 255.0;
        let target = match class {
            Class::Silence => [0.0; 5],
            Class::Closure => only(Shape::Closed, 1.0),
            Class::Fricative => ear.hiss(&ear.powers(wave, tick)),
            Class::Vowel => ear.vowel(&ear.powers(wave, tick)).map(|w| w * loud),
        };
        for shape in Shape::ALL {
            let i = shape as usize;
            let s = f64::from(how.smoothing);
            let keep = match shape {
                Shape::Closed | Shape::Teeth if target[i] > last[i] => 0.0,
                _ if target[i] > last[i] => s * 0.5,
                _ => s,
            };
            last[i] = keep * last[i] + (1.0 - keep) * target[i];
            drawn[i].push(last[i].clamp(0.0, 1.0));
        }
    }
    let mut keys = MouthKeys::default();
    for shape in Shape::ALL {
        let samples = &drawn[shape as usize];
        if samples.iter().any(|w| *w >= SHOWS) {
            let curve = Curve::from_samples(0.0, 1.0, samples, how.tolerance);
            let curve = curve.map_err(|e| e.to_string())?;
            keys.set(shape, Keyed::Curve(curve))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(Heard {
        keys,
        classes: raw.classes,
        method: "shapes",
    })
}

/// A weight for each shape, by `Shape as usize`.
type Weights = [f64; 5];

fn only(shape: Shape, weight: f64) -> Weights {
    let mut out = [0.0; 5];
    out[shape as usize] = weight;
    out
}

/// 0 at `from`, 1 at `to` and past it, whichever is higher.
fn ramp(v: f64, from: f64, to: f64) -> f64 {
    ((v - from) / (to - from)).clamp(0.0, 1.0)
}

/// Reads the shape of the spectrum up to 5 kHz.
struct Ear {
    rate: f64,
    fft: Fft,
    window: Vec<f64>,
    /// The highest frequency listened to, and its bin.
    top: f64,
    bins: usize,
    /// How many terms the smooth curve has.
    terms: usize,
}

/// Where the smooth curve is looked at, Hz apart, and up to where.
const STEP: f64 = 20.0;
const HIGHEST: f64 = 3500.0;
/// A bump this far under the highest is not a resonance of the mouth.
const FAINT: f64 = 0.01;

impl Ear {
    fn new(rate: u32) -> Self {
        let rate = f64::from(rate);
        // A tick or more, so there are several beats of a low voice in it.
        let size = ((rate / f64::from(HZ)) as usize)
            .next_power_of_two()
            .max(64);
        let top = (rate / 2.0).min(5000.0);
        Ear {
            rate,
            fft: Fft::new(size),
            window: hann(size),
            top,
            bins: (top * size as f64 / rate) as usize,
            terms: 2 + 2 * (top / 1000.0) as usize,
        }
    }

    /// The power in each bin up to the top, around the middle of a tick.
    fn powers(&self, wave: &Wave, tick: usize) -> Vec<f64> {
        let size = self.window.len();
        let middle = ((tick as f64 + 0.5) * self.rate / f64::from(HZ)) as usize;
        let channels = usize::from(wave.channels.max(1));
        let mut re: Vec<f64> = (0..size)
            .map(|i| {
                let frame = (middle + i).checked_sub(size / 2);
                let heard = frame.and_then(|f| wave.pcm.get(f * channels..(f + 1) * channels));
                let sum: f64 = heard.unwrap_or(&[]).iter().map(|s| f64::from(*s)).sum();
                sum * self.window[i]
            })
            .collect();
        let mut im = vec![0.0; size];
        self.fft.forward(&mut re, &mut im);
        let mut power = vec![0.0; self.bins + 1];
        powers(&re, &im, &mut power);
        power
    }

    /// "s" is all above 2.5 kHz. The teeth on a lip hiss evenly.
    fn hiss(&self, power: &[f64]) -> Weights {
        let low = (2500.0 * power.len() as f64 / self.top) as usize;
        let all: f64 = power.iter().sum();
        let under: f64 = power.iter().take(low).sum();
        if under > 0.25 * all {
            only(Shape::Teeth, 1.0)
        } else {
            only(Shape::Wide, 0.4)
        }
    }

    /// The shape of a vowel as loud as can be. One whose resonances cannot
    /// be told opens the jaw.
    fn vowel(&self, power: &[f64]) -> Weights {
        let mut bumps = self.resonances(power).into_iter();
        let Some(first) = bumps.find(|f| (200.0..=1000.0).contains(f)) else {
            return only(Shape::Open, 1.0);
        };
        let second = bumps.find(|f| *f >= first + 200.0);
        let open = ramp(first, 350.0, 700.0);
        let mut out = only(Shape::Open, open);
        if let Some(second) = second {
            out[Shape::Wide as usize] = (1.0 - open) * ramp(second, 1700.0, 2200.0);
            out[Shape::Round as usize] = (1.0 - open) * (1.0 - ramp(second, 900.0, 1250.0));
        }
        out
    }

    /// The bumps of a smooth curve through the spectrum, in Hz, the lowest
    /// first: an all-pole fit of `terms` terms (Levinson and Durbin's
    /// steps), from the bins up to the top alone.
    fn resonances(&self, power: &[f64]) -> Vec<f64> {
        let bins = self.bins as f64;
        // A voice falls off with frequency: lift the high end by as much.
        let lifted: Vec<f64> = power
            .iter()
            .enumerate()
            .map(|(b, p)| p * (1.0 + 0.97 * 0.97 - 2.0 * 0.97 * (PI * b as f64 / bins).cos()))
            .collect();
        let mut like: Vec<f64> = (0..=self.terms)
            .map(|k| {
                let sum: f64 = lifted
                    .iter()
                    .enumerate()
                    .map(|(b, p)| {
                        let end = if b == 0 || b == self.bins { 0.5 } else { 1.0 };
                        end * p * (PI * k as f64 * b as f64 / bins).cos()
                    })
                    .sum();
                // 60 Hz of blur, so it follows the mouth and not the pitch.
                let blur = TAU * 60.0 * k as f64 / (2.0 * self.top);
                sum * (-0.5 * blur * blur).exp()
            })
            .collect();
        like[0] *= 1.0001;
        if like[0].is_nan() || like[0] <= 0.0 {
            return Vec::new();
        }
        let mut a = vec![1.0];
        let mut left = like[0];
        for i in 1..=self.terms {
            let miss: f64 = (0..i).map(|j| a[j] * like[i - j]).sum();
            let k = -miss / left;
            a.push(0.0);
            let was = a.clone();
            for j in 1..=i {
                a[j] = was[j] + k * was[i - j];
            }
            left *= 1.0 - k * k;
            if left <= 0.0 {
                break;
            }
        }
        let highest = HIGHEST.min(self.top);
        let curve: Vec<f64> = (0..(highest / STEP) as usize)
            .map(|i| {
                let turn = PI * i as f64 * STEP / self.top;
                let (re, im) = a.iter().enumerate().fold((0.0, 0.0), |(re, im), (k, a)| {
                    let (s, c) = (turn * k as f64).sin_cos();
                    (re + a * c, im - a * s)
                });
                1.0 / (re * re + im * im).max(1e-30)
            })
            .collect();
        let bumps: Vec<usize> = (1..curve.len().saturating_sub(1))
            .filter(|&i| curve[i] > curve[i - 1] && curve[i] >= curve[i + 1])
            .collect();
        let most = bumps.iter().map(|&i| curve[i]).fold(0.0, f64::max);
        let clear = bumps.into_iter().filter(|&i| curve[i] >= FAINT * most);
        clear.map(|i| i as f64 * STEP).collect()
    }
}

#[cfg(test)]
#[path = "mouth_tests.rs"]
mod tests;
