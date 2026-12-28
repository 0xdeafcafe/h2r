//! How far a take is from the recording it should be, moment by moment. Both
//! are laid on the same clock, so this is for a take that keeps the
//! recording's timing: decoded again, filled in or converted. All of it is
//! plain arithmetic (README.md, "How far it is from the recording").
use crate::{audio, measure};

const MELS: usize = 100;
const NEPER_DB: f32 = 8.685_889_6;

/// One take against its recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Apart {
    /// Samples the take is late by, taken off before anything is compared.
    pub late: isize,
    /// The mean distance of the two log mels where the recording sounds, in
    /// dB, each at its own loudness. The same sound twice gives 0.
    pub mel: f32,
    /// The same distance for each third of the bands, low to high.
    pub thirds: [f32; 3],
    /// The middle difference in pitch where both have one, in semitones.
    pub pitch: f32,
    /// The share of what the recording voices that the take voices too.
    pub voiced: f32,
}

/// Where `b` lies best on `a`: the lag of the best match of their loudness
/// a millisecond at a time, 60 ms either way.
fn late(a: &[f32], b: &[f32]) -> isize {
    const MS: usize = 24;
    let loud = |x: &[f32]| -> Vec<f32> {
        x.chunks(MS)
            .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
            .collect()
    };
    let (a, b) = (loud(a), loud(b));
    let score = |lag: isize| -> f32 {
        a.iter()
            .enumerate()
            .filter_map(|(i, x)| Some(x * b.get(usize::try_from(i as isize + lag).ok()?)?))
            .sum()
    };
    let best = (-60..=60).max_by(|x, y| score(*x).total_cmp(&score(*y)));
    best.unwrap_or(0) * MS as isize
}

impl Apart {
    /// `take` against `real`, both at 24 kHz.
    pub fn of(real: &[f32], take: &[f32]) -> Self {
        let late = late(real, take);
        let (real, take) = match usize::try_from(late) {
            Ok(n) => (real, take.get(n..).unwrap_or(&[])),
            Err(_) => (real.get(late.unsigned_abs()..).unwrap_or(&[]), take),
        };
        let n = real.len().min(take.len());
        let (real, take) = (&real[..n], &take[..n]);
        let (a, b) = (audio::mel(real), audio::mel(take));
        let loud = |m: &[f32]| m.iter().sum::<f32>() / MELS as f32;
        let top = a.chunks(MELS).map(loud).fold(f32::MIN, f32::max);
        // Where it sounds: within 30 dB of its loudest moment.
        let sounds: Vec<(&[f32], &[f32])> = a
            .chunks(MELS)
            .zip(b.chunks(MELS))
            .filter(|(x, _)| (top - loud(x)) * NEPER_DB < 30.)
            .collect();
        let count = sounds.len().max(1) as f32;
        let gain = sounds.iter().map(|(x, y)| loud(x) - loud(y)).sum::<f32>() / count;
        let part = |from: usize, to: usize| {
            let far = |(x, y): &(&[f32], &[f32])| {
                let gaps = x[from..to].iter().zip(&y[from..to]);
                gaps.map(|(x, y)| (x - y - gain).abs()).sum::<f32>()
            };
            sounds.iter().map(far).sum::<f32>() * NEPER_DB / (count * (to - from) as f32)
        };
        let (p, q) = (measure::pitches(real), measure::pitches(take));
        let mut steps: Vec<f32> = p
            .iter()
            .zip(&q)
            .filter(|(a, b)| **a > 0. && **b > 0.)
            .map(|(a, b)| 12. * (b / a).log2().abs())
            .collect();
        steps.sort_by(f32::total_cmp);
        let voiced = p.iter().filter(|a| **a > 0.).count().max(1);
        Self {
            late,
            mel: part(0, MELS),
            thirds: [part(0, 33), part(33, 66), part(66, MELS)],
            pitch: steps.get(steps.len() / 2).copied().unwrap_or(f32::NAN),
            voiced: steps.len() as f32 / voiced as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(hz: f32, late: usize) -> Vec<f32> {
        (0..24_000)
            .map(|i| {
                let t = i as f32 - late as f32;
                if !(2_400. ..19_200.).contains(&t) {
                    return 0.;
                }
                let turn = std::f32::consts::TAU * hz * t / 24_000.;
                (1..12)
                    .map(|k| (turn * k as f32).sin() / k as f32)
                    .sum::<f32>()
                    * 0.2
            })
            .collect()
    }

    #[test]
    fn the_same_sound_later_and_quieter_is_no_distance_away() {
        let real = voice(200., 0);
        let take: Vec<f32> = voice(200., 480).iter().map(|x| x * 0.5).collect();
        let apart = Apart::of(&real, &take);
        assert_eq!(apart.late, 480);
        assert!(apart.mel < 0.5, "{apart:?}");
        assert!(apart.pitch < 0.05 && apart.voiced > 0.95, "{apart:?}");
    }

    #[test]
    fn a_tone_higher_is_two_semitones() {
        let apart = Apart::of(&voice(200., 0), &voice(224.49, 0));
        assert!((apart.pitch - 2.).abs() < 0.1, "{apart:?}");
        assert!(apart.mel > 2., "{apart:?}");
    }
}
