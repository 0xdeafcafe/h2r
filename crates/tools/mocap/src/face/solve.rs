use serde::{Deserialize, Serialize};

use crate::FPS;

use super::measure::SEEN;
use super::tracks::MAX_TICKS;
use super::{Calibration, Channel, FaceTake, Track, Tracks};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub track: Track,
    /// Mouth, left/right brow, left/right eye, gaze, head.
    pub confidence: [f32; 7],
    /// Bit per confidence group for interpolated or audio-assisted values.
    pub guessed: u8,
}

impl Sample {
    pub(super) fn enforce_close(&mut self) {
        if self.track.get(Channel::Closed) >= 0.8 {
            self.track.set(Channel::Closed, 1.0);
            self.track.set(Channel::Open, 0.0);
            self.track.set(Channel::Wide, 0.0);
            self.track.set(Channel::Pucker, 0.0);
            self.track.set(Channel::UpperLip, 0.0);
            self.track.set(Channel::LowerLip, 0.0);
            self.track.set(Channel::Teeth, 0.0);
        }
    }
}

pub(super) fn group(channel: Channel) -> usize {
    use Channel::*;
    match channel {
        Open | Wide | Pucker | Closed | UpperLip | LowerLip | Teeth => 0,
        LeftBrowUp | LeftBrowDown => 1,
        RightBrowUp | RightBrowDown => 2,
        LeftBlink => 3,
        RightBlink => 4,
        LookX | LookY => 5,
        Roll | Yaw | Pitch => 6,
    }
}

/// A cue from the local voice analysis or aligned phonemes, one per output tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct AudioCue {
    pub closure: bool,
    pub open: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Clean<'a> {
    pub start: f64,
    /// Exclusive end on the same clock as the source.
    pub end: f64,
    pub audio: &'a [AudioCue],
}

/// Resample good landmark groups independently. Every group without nearby
/// measurements is marked even when audio supplies the missing mouth motion.
pub fn clean(
    take: &FaceTake,
    calibration: &Calibration,
    options: Clean<'_>,
) -> Result<Tracks, String> {
    let Clean { start, end, audio } = options;
    let count = ((end - start) * f64::from(FPS) - 1e-6).ceil();
    if !(1.0..=MAX_TICKS as f64).contains(&count) || !start.is_finite() {
        return Err("A face take needs 1 to 32768 ticks after calibration.".into());
    }
    let mut input: Vec<_> = take
        .observations
        .iter()
        .filter(|o| o.time.is_finite() && o.time >= start - 1e-6 && o.time < end)
        .filter_map(|o| Some((o.time, calibration.measure(o.face.as_ref()?)?)))
        .collect();
    input.sort_by(|a, b| a.0.total_cmp(&b.0));
    input.dedup_by(|a, b| a.0 == b.0);
    if !input.iter().any(|(_, s)| s.confidence[0] >= SEEN) {
        return Err("The take has no usable mouth landmarks after calibration.".into());
    }
    let good: [Vec<_>; 7] = std::array::from_fn(|group| {
        input
            .iter()
            .filter(|(_, s)| s.confidence[group] >= SEEN)
            .collect()
    });
    let mut samples = (0..count as usize).map(|tick| {
        let at = start + tick as f64 / f64::from(FPS);
        let mut sample = Sample::default();
        for (group_index, good) in good.iter().enumerate() {
            let index = good.partition_point(|(time, _)| *time < at);
            let before = index.checked_sub(1).map(|i| good[i]);
            let after = good.get(index).copied();
            let nearest = before.into_iter().chain(after).min_by(|a, b| (a.0 - at).abs().total_cmp(&(b.0 - at).abs()));
            let Some(nearest) = nearest else {
                sample.guessed |= 1 << group_index;
                continue;
            };
            let distance = (nearest.0 - at).abs();
            let inside_gap = matches!((before, after), (Some(a), Some(b)) if b.0 - a.0 > 0.105 && distance > 0.018);
            if distance > 0.056 || inside_gap {
                sample.guessed |= 1 << group_index;
            } else {
                sample.confidence[group_index] = nearest.1.confidence[group_index];
            }
            for channel in Channel::ALL.into_iter().filter(|&channel| group(channel) == group_index) {
                let value = match (before, after) {
                    (Some((a, first)), Some((b, last))) => {
                        let weight = ((at - a) / (b - a)) as f32;
                        let first = first.track.get(channel);
                        let last = last.track.get(channel);
                        if Channel::HEAD.contains(&channel) {
                            let (sin, cos) = (last - first).sin_cos();
                            first + sin.atan2(cos) * weight
                        } else {
                            first + (last - first) * weight
                        }
                    }
                    _ => nearest.1.track.get(channel),
                };
                sample.track.set(channel, value);
            }
        }
        sample
    }).collect::<Vec<_>>();

    // A one-frame contact can fall between output ticks when the file
    // runs at another rate. Give it to the nearest output tick.
    for (time, measured) in &input {
        let tick = ((time - start) * f64::from(FPS)).round() as usize;
        if let Some(sample) = samples.get_mut(tick) {
            for channel in [Channel::Closed, Channel::LeftBlink, Channel::RightBlink] {
                let contact = measured.track.get(channel);
                if measured.confidence[group(channel)] >= SEEN && contact >= 0.8 {
                    sample
                        .track
                        .set(channel, sample.track.get(channel).max(contact));
                }
            }
        }
    }

    let holds = samples
        .iter()
        .enumerate()
        .map(|(i, sample)| {
            let guessed = sample.guessed & 1 != 0;
            let cue = audio.get(i).copied().unwrap_or_default();
            let open = sample.track.get(Channel::Open);
            let visually_closed = !guessed && sample.track.get(Channel::Closed) >= 0.75;
            let heard_closed = cue.closure && (guessed || open < 0.28);
            (
                visually_closed || heard_closed,
                [
                    sample.track.get(Channel::LeftBlink),
                    sample.track.get(Channel::RightBlink),
                ],
            )
        })
        .collect::<Vec<_>>();

    // Two matched passes keep articulation peaks on their source tick.
    // The local speed raises the cutoff during motion and lowers it at rest.
    for channel in Channel::ALL {
        let mut values: Vec<_> = samples.iter().map(|s| s.track.get(channel)).collect();
        if Channel::HEAD.contains(&channel) {
            for i in 1..values.len() {
                let (sin, cos) = (values[i] - values[i - 1]).sin_cos();
                values[i] = values[i - 1] + sin.atan2(cos);
            }
        }
        let keep: Vec<_> = (0..values.len())
            .map(|i| {
                let value = values[i];
                let spread = (value - values[i.saturating_sub(1)])
                    .abs()
                    .max((values[(i + 1).min(values.len() - 1)] - value).abs());
                let cutoff = (3.0 + 300.0 * spread).min(20.0);
                (-std::f32::consts::TAU * cutoff / FPS as f32).exp()
            })
            .collect();
        for i in 1..values.len() {
            let k = (keep[i] * keep[i - 1]).sqrt();
            values[i] += (values[i - 1] - values[i]) * k;
        }
        for i in (0..values.len() - 1).rev() {
            let k = (keep[i] * keep[i + 1]).sqrt();
            values[i] += (values[i + 1] - values[i]) * k;
        }
        for (sample, value) in samples.iter_mut().zip(values) {
            sample.track.set(channel, value);
        }
    }
    for (i, (sample, (closed, blinks))) in samples.iter_mut().zip(holds).enumerate() {
        let cue = audio.get(i).copied().unwrap_or_default();
        if sample.guessed & 1 != 0 {
            if let Some(open) = cue.open.filter(|open| (0.0..=1.0).contains(open)) {
                sample.track.set(Channel::Open, open);
            }
        }
        if closed {
            sample.track.set(Channel::Closed, 1.0);
            sample.enforce_close();
        } else {
            // The passes may soften the shoulders of a closure. Only the
            // original contact or an audio-supported contact is fully closed.
            let weight = sample.track.get(Channel::Closed).min(0.79);
            sample.track.set(Channel::Closed, weight);
        }
        for (blink, channel) in blinks
            .into_iter()
            .zip([Channel::LeftBlink, Channel::RightBlink])
        {
            if blink >= 0.8 {
                sample.track.set(channel, blink);
            }
        }
    }
    Ok(Tracks { start, samples })
}

#[cfg(test)]
mod tests;
