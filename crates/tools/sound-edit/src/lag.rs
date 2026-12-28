//! How far a mouth curve runs behind the sound it is of, worked out from the
//! two of them, and the same curve moved by that much. A line of the disc
//! runs about a third of a second behind; one drawn from its sound does not.
//!
//! The sound's loudness and the curve are laid over each other at every
//! distance up to [`FURTHEST`], and the one where they rise and fall together
//! best (their correlation over the ticks both have) is the answer.
use crate::Wave;
use crate::lipsync::{Key, Measure, measure};

/// The furthest the two are laid apart, in ticks: half a second.
pub const FURTHEST: usize = 15;
/// Ticks apart that nobody sees.
const SEEN: usize = 1;
/// How well the two have to go together, 0 to 1, for the answer to mean
/// anything.
const TOGETHER: f64 = 0.4;
/// The fewest ticks that are compared.
const FEWEST: usize = 8;

/// How the ticks of `a` and `b` go together, -1 to 1. None when either is the
/// same all through.
fn correlation(a: &[f64], b: &[f64]) -> Option<f64> {
    let count = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / count, b.iter().sum::<f64>() / count);
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - ma, y - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    (aa > 1e-9 && bb > 1e-9).then(|| ab / (aa * bb).sqrt())
}

/// How many ticks `curve` runs behind `wave`: under 0 when it runs ahead, 0
/// when nobody would see them apart. Refused when it cannot be told: a sound
/// or a mouth with nothing in it, or two that do not go together.
pub fn behind(wave: &Wave, curve: &[u8]) -> Result<i32, String> {
    if curve.iter().all(|open| *open == 0) {
        return Err("The mouth never opens".into());
    }
    // As a jaw follows loudness: a loud word does not drown a quiet one.
    let loud: Vec<f64> = measure(wave, curve.len()).iter().map(|m: &Measure| m.rms.powf(0.6)).collect();
    let open: Vec<f64> = curve.iter().map(|b| f64::from(*b) / 255.0).collect();
    let most = FURTHEST.min(open.len() / 2);
    let mut best: Option<(f64, i32)> = None;
    // The nearest first, so that of two as good the nearer is taken.
    for by in (0..=most as i32).flat_map(|n| [n, -n]) {
        let apart = by.unsigned_abs() as usize;
        let count = open.len() - apart;
        if count < FEWEST {
            break;
        }
        let (from_loud, from_open) = if by < 0 { (apart, 0) } else { (0, apart) };
        let Some(fits) = correlation(&loud[from_loud..from_loud + count], &open[from_open..from_open + count]) else { continue };
        if best.is_none_or(|(most, _)| fits > most + 1e-6) {
            best = Some((fits, by));
        }
    }
    match best {
        None => Err("The line is too short, or the same all through".into()),
        Some((fits, _)) if fits < TOGETHER => Err("The mouth does not follow this sound, so there is no telling how far apart they are".into()),
        Some((_, by)) if by.unsigned_abs() as usize <= SEEN => Ok(0),
        Some((_, by)) => Ok(by),
    }
}

/// `curve` `by` ticks earlier (later under 0), as long as it was. The mouth
/// is shut where nothing comes in.
pub fn earlier(curve: &[u8], by: i32) -> Vec<u8> {
    let at = |tick: usize| usize::try_from(tick as i64 + i64::from(by)).ok();
    (0..curve.len()).map(|tick| at(tick).and_then(|n| curve.get(n)).copied().unwrap_or(0)).collect()
}

/// The keys of a curve of `ticks` ticks `by` ticks earlier (later under 0).
/// One that would go over an end stands at that end, the nearest of them.
pub fn keys_earlier(keys: &[Key], by: i32, ticks: usize) -> Vec<Key> {
    let last = ticks.saturating_sub(1) as i64;
    let mut out: Vec<Key> = Vec::with_capacity(keys.len());
    for key in keys {
        let tick = (key.tick as i64 - i64::from(by)).clamp(0, last) as usize;
        match out.last_mut() {
            // Over the start the last to go is the nearest, over the end the first.
            Some(before) if before.tick == tick => {
                if tick == 0 {
                    *before = Key { tick, ..*key };
                }
            }
            _ => out.push(Key { tick, ..*key }),
        }
    }
    out
}

#[cfg(test)]
#[path = "lag_tests.rs"]
mod tests;
