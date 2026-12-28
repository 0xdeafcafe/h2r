//! Mouth curves. Halo 2's mouth data is one jaw-aperture byte (0..=255) per
//! 30 Hz tick; the editor shows it as keys (a sparse view of the curve) and
//! writes back a curve of the same tick count. `auto` draws a curve from the
//! audio with our own method; it claims nothing about how retail curves were
//! made.
use serde::{Deserialize, Serialize};

use crate::Wave;

/// Mouth ticks per second.
pub const HZ: u32 = 30;

/// The ticks a line of `frames` samples has: its length, rounded up.
pub fn ticks(frames: usize, rate: u32) -> usize {
    (frames as u64 * u64::from(HZ)).div_ceil(u64::from(rate.max(1))) as usize
}

/// Above this zero-crossing rate (crossings per sample) and high-band share
/// a voiced tick is a fricative.
const FRICATIVE_ZCR: f64 = 0.3;
const FRICATIVE_HIGH: f64 = 0.35;

/// Below this share of the loudest tick's RMS a tick is silence.
const SILENCE: f64 = 0.06;

/// One key of a mouth curve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub tick: usize,
    /// Jaw aperture, 0 (closed) to 1 (open).
    pub value: f32,
}

/// How authored keys join when they are baked to the game's mouth ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Between {
    #[default]
    Linear,
    Smooth,
}

impl Between {
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Straight lines",
            Self::Smooth => "Smooth",
        }
    }

    pub fn is_linear(&self) -> bool {
        *self == Self::Linear
    }
}

/// The glyph a mouth value draws as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Under 0.08.
    Closed,
    /// Under 0.33.
    Narrow,
    /// Under 0.66.
    Mid,
    Open,
}

/// The shape `value` draws as (a value that is not a number is closed).
pub fn shape_of(value: f32) -> Shape {
    if !(value >= 0.08) {
        Shape::Closed
    } else if value < 0.33 {
        Shape::Narrow
    } else if value < 0.66 {
        Shape::Mid
    } else {
        Shape::Open
    }
}

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Closed => "closed",
            Shape::Narrow => "narrow",
            Shape::Mid => "mid",
            Shape::Open => "open",
        }
    }
}

fn check_value(value: f32) -> Result<(), String> {
    if (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        Err(format!("value {value} is not within 0..=1"))
    }
}

/// Keys that redraw `curve` within `tolerance` (0..1 of full scale):
/// Ramer-Douglas-Peucker over (tick, value / 255), measuring the vertical
/// distance from the line, which is the error the redrawn curve has. Always
/// the first and last tick; tolerance 0 keeps every tick whose value is not
/// on the straight line between its kept neighbours. Empty curve, no keys.
pub fn keys_from_curve(curve: &[u8], tolerance: f32) -> Vec<Key> {
    let Some(last) = curve.len().checked_sub(1) else {
        return Vec::new();
    };
    // In bytes, with room for rounding so a point on the line stays off.
    let limit = f64::from(tolerance.max(0.0)) * 255.0 + 1e-9;
    let mut keep = vec![false; curve.len()];
    keep[0] = true;
    keep[last] = true;
    let mut spans = vec![(0, last)];
    while let Some((a, b)) = spans.pop() {
        if b <= a + 1 {
            continue;
        }
        let (va, vb) = (f64::from(curve[a]), f64::from(curve[b]));
        let mut far = (0.0, a);
        for i in a + 1..b {
            let line = va + (vb - va) * (i - a) as f64 / (b - a) as f64;
            let off = (f64::from(curve[i]) - line).abs();
            if off > far.0 {
                far = (off, i);
            }
        }
        if far.0 > limit {
            keep[far.1] = true;
            spans.push((a, far.1));
            spans.push((far.1, b));
        }
    }
    keep.iter()
        .enumerate()
        .filter(|&(_, &k)| k)
        .map(|(tick, _)| Key {
            tick,
            value: f32::from(curve[tick]) / 255.0,
        })
        .collect()
}

fn byte(v: f64) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The curve of `ticks` bytes the keys draw: linear between keys, the first
/// key's value before it, the last's after it; each value * 255 rounded.
/// Refused: no keys, a tick at or past `ticks`, ticks not strictly rising,
/// a value outside 0..=1 or not a number.
pub fn curve_from_keys(keys: &[Key], ticks: usize) -> Result<Vec<u8>, String> {
    draw_keys(keys, ticks, Between::Linear)
}

/// Bake straight or smooth joins while keeping the same endpoint values.
pub fn draw_keys(keys: &[Key], ticks: usize, between: Between) -> Result<Vec<u8>, String> {
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return Err("a curve needs at least one key".into());
    };
    for (i, k) in keys.iter().enumerate() {
        check_value(k.value).map_err(|e| format!("key {i}: {e}"))?;
        if k.tick >= ticks {
            return Err(format!(
                "key {i}: tick {} is past the curve's {ticks} ticks",
                k.tick
            ));
        }
        if i > 0 && keys[i - 1].tick >= k.tick {
            return Err(format!(
                "key {i}: tick {} does not come after tick {}",
                k.tick,
                keys[i - 1].tick
            ));
        }
    }
    let mut out = Vec::with_capacity(ticks);
    // keys[j].tick <= t < keys[j + 1].tick between the first and last key.
    let mut j = 0;
    for t in 0..ticks {
        if t <= first.tick {
            out.push(byte(f64::from(first.value)));
        } else if t >= last.tick {
            out.push(byte(f64::from(last.value)));
        } else {
            while keys[j + 1].tick <= t {
                j += 1;
            }
            let (a, b) = (keys[j], keys[j + 1]);
            let f = (t - a.tick) as f64 / (b.tick - a.tick) as f64;
            let f = match between {
                Between::Linear => f,
                Between::Smooth => f * f * (3.0 - 2.0 * f),
            };
            let (va, vb) = (f64::from(a.value), f64::from(b.value));
            out.push(byte(va + (vb - va) * f));
        }
    }
    Ok(out)
}

/// Put `key` in order among `keys` (replacing a key at the same tick); its
/// index. Refused when its value is outside 0..=1.
pub fn add_key(keys: &mut Vec<Key>, key: Key) -> Result<usize, String> {
    check_value(key.value)?;
    Ok(match keys.binary_search_by_key(&key.tick, |k| k.tick) {
        Ok(i) => {
            keys[i] = key;
            i
        }
        Err(i) => {
            keys.insert(i, key);
            i
        }
    })
}

fn no_key(index: usize, len: usize) -> String {
    format!("no key {index}: the curve has {len}")
}

/// Take key `index` out; the last key is never removed.
pub fn remove_key(keys: &mut Vec<Key>, index: usize) -> Result<Key, String> {
    if index >= keys.len() {
        return Err(no_key(index, keys.len()));
    }
    if keys.len() == 1 {
        return Err("a curve keeps at least one key".into());
    }
    Ok(keys.remove(index))
}

/// Move key `index` to `tick` and `value`; refused when it would reach or
/// pass a neighbour's tick, or the value is outside 0..=1. Its index
/// (unchanged).
pub fn move_key(keys: &mut [Key], index: usize, tick: usize, value: f32) -> Result<usize, String> {
    if index >= keys.len() {
        return Err(no_key(index, keys.len()));
    }
    check_value(value)?;
    if let Some(before) = index.checked_sub(1).map(|i| keys[i]) {
        if tick <= before.tick {
            return Err(format!(
                "tick {tick} reaches key {} at tick {}",
                index - 1,
                before.tick
            ));
        }
    }
    if let Some(after) = keys.get(index + 1) {
        if tick >= after.tick {
            return Err(format!(
                "tick {tick} reaches key {} at tick {}",
                index + 1,
                after.tick
            ));
        }
    }
    keys[index] = Key { tick, value };
    Ok(index)
}

/// What a tick of audio sounds like, as far as the mouth goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Silence,
    /// Voiced: the jaw follows loudness.
    Vowel,
    /// Hiss (s, f, sh): the jaw stays narrow.
    Fricative,
    /// The silent tick before a voiced onset: the lips meet (a plosive or m).
    Closure,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Silence => "silence",
            Class::Vowel => "vowel",
            Class::Fricative => "fricative",
            Class::Closure => "closure",
        }
    }
}

/// How `auto` draws a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoOptions {
    /// Loudness to aperture, 0..=4.
    pub gain: f32,
    /// How much of the last tick each tick keeps, 0..=0.95.
    pub smoothing: f32,
    /// Classify ticks (needs 8000 Hz or more); loudness alone otherwise.
    pub phonemes: bool,
}

/// A drawn mouth curve.
#[derive(Clone, Debug, PartialEq)]
pub struct Auto {
    pub curve: Vec<u8>,
    pub classes: Vec<Class>,
    /// "phonemes" or "energy": the method used.
    pub method: &'static str,
}

/// One tick of the mono mix.
pub(crate) struct Measure {
    pub(crate) rms: f64,
    /// Sign changes per sample pair.
    zcr: f64,
    /// Energy of the first difference over four times the energy: 0 for
    /// DC, about 0.5 for white noise, 1 at the Nyquist rate.
    high: f64,
}

pub(crate) fn measure(wave: &Wave, ticks: usize) -> Vec<Measure> {
    let ch = usize::from(wave.channels.max(1));
    let frames = wave.frames();
    let rate = u64::from(wave.rate);
    let scale = 1.0 / (32768.0 * ch as f64);
    let sample = |f: usize| {
        wave.pcm[f * ch..f * ch + ch]
            .iter()
            .map(|&s| f64::from(s))
            .sum::<f64>()
            * scale
    };
    (0..ticks as u64)
        .map(|t| {
            let from = (t * rate / u64::from(HZ)) as usize;
            let to = ((t + 1) * rate / u64::from(HZ)) as usize;
            // Frames past the audio are silence.
            let x: Vec<f64> = (from..to.min(frames)).map(sample).collect();
            let energy: f64 = x.iter().map(|v| v * v).sum();
            let diff: f64 = x.windows(2).map(|w| (w[1] - w[0]) * (w[1] - w[0])).sum();
            let crossings = x
                .windows(2)
                .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
                .count();
            Measure {
                rms: (energy / (to - from).max(1) as f64).sqrt(),
                zcr: if x.len() > 1 {
                    crossings as f64 / (x.len() - 1) as f64
                } else {
                    0.0
                },
                high: if energy > 0.0 {
                    diff / (4.0 * energy)
                } else {
                    0.0
                },
            }
        })
        .collect()
}

/// A mouth curve of `ticks` ticks from the audio (ticks past its end are
/// silence). Ours, not retail's method.
///
/// Energy (the fallback): each tick's RMS over the loudest tick's, times
/// `gain`, at most 1; then `v = smoothing * previous + (1 - smoothing) * v`
/// from a closed mouth; a tick is a vowel when its value is over 0.05,
/// silence otherwise.
///
/// Phonemes (asked for, at 8000 Hz or more): silence under 0.06 of the
/// loudest RMS (closed); a fricative when the zero-crossing rate is over 0.3
/// and the high-band share over 0.35 (0.3 of the energy value); a vowel
/// otherwise (`(rms / loudest) ^ 0.6 * gain`, at most 1); the one silent
/// tick before a vowel is a closure (closed). Then smoothing that opens
/// faster than it closes: half `smoothing` on the way up, `smoothing` on the
/// way down.
///
/// Refused: no ticks, gain outside 0..=4, smoothing outside 0..=0.95.
pub fn auto(wave: &Wave, ticks: usize, opts: &AutoOptions) -> Result<Auto, String> {
    if ticks == 0 {
        return Err("ticks: a curve has at least one tick".into());
    }
    if !(0.0..=4.0).contains(&opts.gain) {
        return Err(format!("gain: {} is not within 0..=4", opts.gain));
    }
    if !(0.0..=0.95).contains(&opts.smoothing) {
        return Err(format!(
            "smoothing: {} is not within 0..=0.95",
            opts.smoothing
        ));
    }
    let phonemes = opts.phonemes && wave.rate >= 8000;
    let method = if phonemes { "phonemes" } else { "energy" };
    let ticked = measure(wave, ticks);
    let loudest = ticked.iter().map(|m| m.rms).fold(0.0, f64::max);
    if !(loudest > 0.0) {
        return Ok(Auto {
            curve: vec![0; ticks],
            classes: vec![Class::Silence; ticks],
            method,
        });
    }
    let (gain, s) = (f64::from(opts.gain), f64::from(opts.smoothing));
    let energy = |m: &Measure| (m.rms / loudest * gain).min(1.0);
    let mut prev = 0.0;
    let (values, classes): (Vec<f64>, Vec<Class>) = if phonemes {
        let mut classes: Vec<Class> = ticked
            .iter()
            .map(|m| {
                if m.rms < SILENCE * loudest {
                    Class::Silence
                } else if m.zcr > FRICATIVE_ZCR && m.high > FRICATIVE_HIGH {
                    Class::Fricative
                } else {
                    Class::Vowel
                }
            })
            .collect();
        for t in 1..ticks {
            if classes[t] == Class::Vowel && classes[t - 1] == Class::Silence {
                classes[t - 1] = Class::Closure;
            }
        }
        let values: Vec<f64> = ticked
            .iter()
            .zip(&classes)
            .map(|(m, c)| {
                let target = match c {
                    Class::Silence | Class::Closure => 0.0,
                    Class::Fricative => 0.3 * energy(m),
                    Class::Vowel => ((m.rms / loudest).powf(0.6) * gain).min(1.0),
                };
                let keep = if target > prev { s * 0.5 } else { s };
                prev = keep * prev + (1.0 - keep) * target;
                prev
            })
            .collect();
        (values, classes)
    } else {
        let values: Vec<f64> = ticked
            .iter()
            .map(|m| {
                prev = s * prev + (1.0 - s) * energy(m);
                prev
            })
            .collect();
        let classes: Vec<Class> = values
            .iter()
            .map(|&v| {
                if v > 0.05 {
                    Class::Vowel
                } else {
                    Class::Silence
                }
            })
            .collect();
        (values, classes)
    };
    Ok(Auto {
        curve: values.into_iter().map(byte).collect(),
        classes,
        method,
    })
}

#[cfg(test)]
#[path = "lipsync_tests.rs"]
mod tests;
