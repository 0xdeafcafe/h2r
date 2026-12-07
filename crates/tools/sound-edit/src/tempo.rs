//! A clip's beat, found so loop points can snap to it. Our own estimate
//! from onset strength and its autocorrelation; it claims nothing about how
//! retail music was cut or looped.
use serde::Serialize;

use crate::Wave;

/// The slowest and fastest tempo searched, beats per minute.
const MIN_BPM: f64 = 60.0;
const MAX_BPM: f64 = 180.0;

/// Below this confidence the clip has no beat.
const FLOOR: f64 = 0.1;

/// Added to each hop's energy before its log, so silence sits at a floor
/// near -60 dB rather than minus infinity.
const EPS: f64 = 1e-6;

/// The most beats `beats` lists.
const MAX_BEATS: usize = 100_000;

/// A clip's beat.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Tempo {
    /// Beats per minute.
    pub bpm: f64,
    /// Milliseconds per beat.
    pub beat_ms: f64,
    /// The first beat, in `[0, beat_ms)`.
    pub offset_ms: f64,
    /// 0 to 1: the onset autocorrelation at the beat over that at lag zero.
    pub confidence: f64,
}

/// The gentle preference that breaks near-ties between a tempo and its
/// double or half: 1 within 90..=150 BPM, falling linearly to 0.85 at 60
/// and 180, so a clear peak outside the band still wins.
fn weight(bpm: f64) -> f64 {
    let outside = if bpm < 90.0 {
        90.0 - bpm
    } else if bpm > 150.0 {
        bpm - 150.0
    } else {
        0.0
    };
    1.0 - 0.15 * (outside / 30.0).min(1.0)
}

/// Onset strength per hop of about 10 ms (the rise of log energy from the
/// hop before, never below zero), and the hop's length in milliseconds.
fn onsets(wave: &Wave) -> (Vec<f64>, f64) {
    let ch = usize::from(wave.channels.max(1));
    let rate = wave.rate.max(1);
    let hop = (rate / 100).max(1) as usize;
    let hop_ms = hop as f64 * 1000.0 / f64::from(rate);
    let scale = 1.0 / (32768.0 * ch as f64);
    let energy: Vec<f64> = (0..wave.frames() / hop)
        .map(|h| {
            let sum: f64 = (h * hop..(h + 1) * hop)
                .map(|f| {
                    let s = wave.pcm[f * ch..f * ch + ch]
                        .iter()
                        .map(|&x| f64::from(x))
                        .sum::<f64>()
                        * scale;
                    s * s
                })
                .sum();
            sum / hop as f64
        })
        .collect();
    let mut onset = vec![0.0; energy.len()];
    for t in 1..energy.len() {
        onset[t] = ((energy[t] + EPS).ln() - (energy[t - 1] + EPS).ln()).max(0.0);
    }
    (onset, hop_ms)
}

/// The clip's beat, between 60 and 180 BPM. None when the clip is under
/// 2 s, silent, or has no beat above the confidence floor (0.1).
pub fn detect(wave: &Wave) -> Option<Tempo> {
    if wave.rate == 0 || wave.frames() < 2 * wave.rate as usize || wave.pcm.iter().all(|&s| s == 0)
    {
        return None;
    }
    let (onset, hop_ms) = onsets(wave);
    let n = onset.len();
    if n < 3 {
        return None;
    }
    let mean = onset.iter().sum::<f64>() / n as f64;
    let x: Vec<f64> = onset.iter().map(|o| o - mean).collect();
    // Unbiased: long lags are not penalised for having fewer pairs.
    let corr = |lag: usize| (0..n - lag).map(|t| x[t] * x[t + lag]).sum::<f64>() / (n - lag) as f64;
    let zero = corr(0);
    if !(zero > 0.0) {
        return None;
    }
    let lo = (60_000.0 / (MAX_BPM * hop_ms)).ceil().max(1.0) as usize;
    let hi = ((60_000.0 / (MIN_BPM * hop_ms)).floor() as usize).min(n - 2);
    if lo > hi {
        return None;
    }
    // r[i] is the lag lo - 1 + i: one each side of the range for the refinement.
    let r: Vec<f64> = (lo - 1..=hi + 1).map(corr).collect();
    let mut best = 1;
    let mut best_score = f64::NEG_INFINITY;
    for i in 1..r.len() - 1 {
        let lag = (lo - 1 + i) as f64;
        let score = r[i] * weight(60_000.0 / (lag * hop_ms));
        if score > best_score {
            best = i;
            best_score = score;
        }
    }
    let confidence = (r[best] / zero).clamp(0.0, 1.0);
    if confidence < FLOOR {
        return None;
    }
    // A parabola through the peak and its neighbours places it between lags.
    let (a, b, c) = (r[best - 1], r[best], r[best + 1]);
    let bend = a - 2.0 * b + c;
    let shift = if bend < 0.0 {
        (0.5 * (a - c) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let lag = (lo - 1 + best) as f64 + shift;
    let beat_ms = lag * hop_ms;

    // The phase whose comb of onsets is strongest; a hop either side of a
    // tooth counts half, so a slightly-off beat length still lines up.
    let at = |i: usize| onset.get(i).copied().unwrap_or(0.0);
    let near = |i: usize| at(i) + 0.5 * (i.checked_sub(1).map_or(0.0, at) + at(i + 1));
    let mut phase = 0;
    let mut top = f64::NEG_INFINITY;
    let mut p = 0usize;
    while (p as f64) < lag {
        let mut sum = 0.0;
        let mut k = 0.0;
        loop {
            let pos = (p as f64 + k * lag).round() as usize;
            if pos >= n {
                break;
            }
            sum += near(pos);
            k += 1.0;
        }
        if sum > top {
            top = sum;
            phase = p;
        }
        p += 1;
    }
    Some(Tempo {
        bpm: 60_000.0 / beat_ms,
        beat_ms,
        offset_ms: phase as f64 * hop_ms,
        confidence,
    })
}

impl Tempo {
    fn usable(&self) -> bool {
        self.beat_ms > 0.0 && self.beat_ms.is_finite() && self.offset_ms.is_finite()
    }

    /// The beat nearest `ms` (`offset_ms + k * beat_ms`, k may be zero or
    /// negative), never a time below 0. `ms` itself (at least 0) when the
    /// tempo has no usable beat.
    pub fn snap(&self, ms: f64) -> f64 {
        if !self.usable() || !ms.is_finite() {
            return ms.max(0.0);
        }
        let k = ((ms - self.offset_ms) / self.beat_ms).round();
        let t = self.offset_ms + k * self.beat_ms;
        if t < 0.0 {
            (t + self.beat_ms * (-t / self.beat_ms).ceil()).max(0.0)
        } else {
            t
        }
    }

    /// Beat times from `from_ms` up to `to_ms` inclusive, none below 0, at
    /// most 100 000 of them.
    pub fn beats(&self, from_ms: f64, to_ms: f64) -> Vec<f64> {
        if !self.usable() || !from_ms.is_finite() || !to_ms.is_finite() {
            return Vec::new();
        }
        let first = ((from_ms.max(0.0) - self.offset_ms) / self.beat_ms).ceil();
        (0..MAX_BEATS)
            .map(|i| self.offset_ms + (first + i as f64) * self.beat_ms)
            .take_while(|&t| t <= to_ms)
            .collect()
    }
}

#[cfg(test)]
#[path = "tempo_tests.rs"]
mod tests;
