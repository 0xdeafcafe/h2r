use std::sync::Arc;

use anyhow::{Context, Result, ensure};

use crate::{SAMPLE_RATE, Stop};

pub type Stereo = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioKind {
    Dialogue,
    Sound,
    Music,
}

#[derive(Clone, Debug)]
pub struct AudioClip {
    pub start: f64,
    pub samples: Arc<[Stereo]>,
    pub gain: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    pub kind: AudioKind,
}

const BLOCK: usize = 4096;
// Match dialogue ducking in the short-film timeline.
const UNDER_TALK: f32 = 0.31;
const ATTACK: usize = 100 * SAMPLE_RATE as usize / 1000;
const RELEASE: usize = 220 * SAMPLE_RATE as usize / 1000;

struct Clip<'a> {
    clip: &'a AudioClip,
    start: i64,
    fade_in: f64,
    fade_out: f64,
}

impl Clip<'_> {
    fn gain(&self, source: usize) -> f64 {
        let ramp_in = (source as f64 / self.fade_in.max(1.0)).min(1.0);
        let last = self.clip.samples.len() - 1;
        let ramp_out = ((last - source) as f64 / self.fade_out.max(1.0)).min(1.0);
        let fade_in = if self.fade_in > 0.0 { ramp_in } else { 1.0 };
        let fade_out = if self.fade_out > 0.0 { ramp_out } else { 1.0 };
        f64::from(self.clip.gain) * fade_in.min(fade_out)
    }
}

/// Mix stereo 48 kHz clips to the supplied length. Music dips around dialogue
/// clips. A shared stereo gain preserves the mix balance when peaks exceed headroom.
pub fn mix(sample_count: usize, clips: &[AudioClip], stop: &Stop) -> Result<Vec<Stereo>> {
    stop.check()?;
    let clips: Vec<_> = clips
        .iter()
        .map(|clip| {
            let start = (clip.start * f64::from(SAMPLE_RATE)).round();
            let fade_in = clip.fade_in * f64::from(SAMPLE_RATE);
            let fade_out = clip.fade_out * f64::from(SAMPLE_RATE);
            ensure!(
                start.is_finite()
                    && start.abs() < i64::MAX as f64
                    && fade_in.is_finite()
                    && fade_in >= 0.0
                    && fade_out.is_finite()
                    && fade_out >= 0.0
                    && clip.gain.is_finite()
                    && clip.gain >= 0.0,
                "A sound clip has an invalid start, fade or loudness."
            );
            Ok(Clip {
                clip,
                start: start as i64,
                fade_in,
                fade_out,
            })
        })
        .collect::<Result<_>>()?;

    if clips.is_empty() {
        return vec_with(sample_count, [0.0; 2]);
    }

    let mut sums = vec_with(sample_count, [0.0_f64; 2])?;
    let mut duck = vec_with(sample_count, 1.0_f32)?;
    for item in &clips {
        if item.clip.kind != AudioKind::Dialogue
            || item.clip.gain == 0.0
            || item.clip.samples.is_empty()
        {
            continue;
        }
        let end = item.start.saturating_add(item.clip.samples.len() as i64);
        let first = item
            .start
            .saturating_sub(ATTACK as i64)
            .clamp(0, sample_count as i64);
        let last = end
            .saturating_add(RELEASE as i64)
            .clamp(0, sample_count as i64);
        for (block, levels) in duck[first as usize..last as usize]
            .chunks_mut(BLOCK)
            .enumerate()
        {
            stop.check()?;
            for (offset, gain) in levels.iter_mut().enumerate() {
                let frame = first + (block * BLOCK + offset) as i64;
                let before = item.start.saturating_sub(frame) as f32 / ATTACK as f32;
                let after = frame.saturating_sub(end) as f32 / RELEASE as f32;
                let part = before.max(after).clamp(0.0, 1.0);
                let ramp = part * part * (3.0 - 2.0 * part);
                *gain = gain.min(UNDER_TALK + (1.0 - UNDER_TALK) * ramp);
            }
        }
    }

    for item in &clips {
        let source = item.start.saturating_neg().max(0) as usize;
        let dest = item.start.max(0) as usize;
        let len =
            (item.clip.samples.len().saturating_sub(source)).min(sample_count.saturating_sub(dest));
        if len == 0 {
            continue;
        }
        for block in (0..len).step_by(BLOCK) {
            stop.check()?;
            for i in block..(block + BLOCK).min(len) {
                let sample = item.clip.samples[source + i];
                ensure!(
                    sample.iter().all(|value| value.is_finite()),
                    "A sound clip contains an invalid sample."
                );
                let ducked = if item.clip.kind == AudioKind::Music {
                    duck[dest + i]
                } else {
                    1.0
                };
                let gain = item.gain(source + i) * f64::from(ducked);
                sums[dest + i][0] += f64::from(sample[0]) * gain;
                sums[dest + i][1] += f64::from(sample[1]) * gain;
            }
        }
    }

    // Leave room for the AAC encode/decode round trip.
    let mut peak = 1.0_f64;
    for block in sums.chunks(BLOCK) {
        stop.check()?;
        peak = block
            .iter()
            .flatten()
            .fold(peak, |a, b| a.max(b.abs() / 0.95));
    }
    let mut mixed = Vec::new();
    mixed
        .try_reserve_exact(sample_count)
        .context("Not enough memory to mix the sound.")?;
    for block in sums.chunks(BLOCK) {
        stop.check()?;
        mixed.extend(
            block
                .iter()
                .map(|[left, right]| [(left / peak) as f32, (right / peak) as f32]),
        );
    }
    Ok(mixed)
}

fn vec_with<T: Clone>(count: usize, value: T) -> Result<Vec<T>> {
    let mut vec = Vec::new();
    vec.try_reserve_exact(count)
        .context("Not enough memory to mix the sound.")?;
    vec.resize(count, value);
    Ok(vec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(kind: AudioKind, start: f64, sample: Stereo, len: usize) -> AudioClip {
        AudioClip {
            kind,
            start,
            samples: vec![sample; len].into(),
            gain: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }

    #[test]
    fn music_ducks_with_ramps_under_overlapping_talk() {
        let sample_count = 48_000;
        let music = clip(AudioKind::Music, 0.0, [0.4, 0.4], sample_count);
        let talk = clip(AudioKind::Dialogue, 0.3, [0.2, 0.0], 4_800);
        let other = clip(AudioKind::Dialogue, 0.35, [0.2, 0.0], 4_800);
        let mixed = mix(sample_count, &[music, talk, other], &Stop::default()).unwrap();
        assert_eq!(mixed[0], [0.4, 0.4]);
        assert!((mixed[12_000][0] - 0.262).abs() < 0.001);
        assert!((mixed[18_000][0] - 0.524).abs() < 0.001);
        assert!((mixed[18_000][1] - 0.124).abs() < 0.001);
        assert!((mixed[26_880][0] - 0.262).abs() < 0.001);
        assert_eq!(mixed[34_000], [0.4, 0.4]);
    }

    #[test]
    fn pre_roll_fades_and_global_peak_gain_preserve_balance() {
        let mut first = clip(AudioKind::Sound, -2.0 / 48_000.0, [1.0, 0.5], 7);
        first.fade_in = 4.0 / 48_000.0;
        first.fade_out = 1.0 / 48_000.0;
        first.gain = 2.0;
        let mixed = mix(6, &[first], &Stop::default()).unwrap();
        assert_eq!(mixed[0], [0.475, 0.2375]);
        assert_eq!(mixed[2], [0.95, 0.475]);
        assert_eq!(mixed[4], [0.0, 0.0]);
        assert_eq!(mixed[5], [0.0, 0.0]);
    }
}
