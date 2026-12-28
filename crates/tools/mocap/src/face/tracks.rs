use std::collections::BTreeMap;

use glam::{EulerRot, Quat};
use serde::{Deserialize, Serialize};

use crate::FPS;

use super::solve::Sample;

pub const MAX_TICKS: usize = 32_768;

/// Apply the captured turn to a game-space local head rotation. Halo's
/// axes are forward X, left Y, up Z. Vision's roll looks at the actor
/// from the front and its pitch is positive for a downward nod.
pub fn head_rotation(base: crate::Quat, [roll, yaw, pitch]: [f32; 3]) -> crate::Quat {
    let turn = Quat::from_euler(EulerRot::ZYX, yaw, pitch, -roll);
    (Quat::from_array(base) * turn).normalize().to_array()
}

#[repr(usize)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Open,
    Wide,
    Pucker,
    Closed,
    UpperLip,
    LowerLip,
    Teeth,
    LeftBrowUp,
    LeftBrowDown,
    RightBrowUp,
    RightBrowDown,
    LeftBlink,
    RightBlink,
    LookX,
    LookY,
    Roll,
    Yaw,
    Pitch,
}

impl Channel {
    pub const COUNT: usize = 18;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Open,
        Self::Wide,
        Self::Pucker,
        Self::Closed,
        Self::UpperLip,
        Self::LowerLip,
        Self::Teeth,
        Self::LeftBrowUp,
        Self::LeftBrowDown,
        Self::RightBrowUp,
        Self::RightBrowDown,
        Self::LeftBlink,
        Self::RightBlink,
        Self::LookX,
        Self::LookY,
        Self::Roll,
        Self::Yaw,
        Self::Pitch,
    ];
    pub const MOUTH: [Self; 7] = [
        Self::Open,
        Self::Wide,
        Self::Pucker,
        Self::Closed,
        Self::UpperLip,
        Self::LowerLip,
        Self::Teeth,
    ];
    pub const HEAD: [Self; 3] = [Self::Roll, Self::Yaw, Self::Pitch];
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track([f32; Channel::COUNT]);

impl Track {
    pub fn get(&self, channel: Channel) -> f32 {
        self.0[channel as usize]
    }

    pub fn set(&mut self, channel: Channel, value: f32) {
        self.0[channel as usize] = value;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tracks {
    /// Time of tick zero on the capture clock.
    pub start: f64,
    pub samples: Vec<Sample>,
}

impl Tracks {
    /// The mouth aperture bytes for a sound's 30 Hz gestalt curve.
    pub fn mouth_curve(&self) -> Vec<u8> {
        self.samples
            .iter()
            .map(|sample| (sample.track.get(Channel::Open).clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect()
    }

    /// Radians, in roll, yaw, pitch order, for the animation or cutscene.
    pub fn head(&self) -> Vec<[f32; 3]> {
        self.samples
            .iter()
            .map(|sample| Channel::HEAD.map(|channel| sample.track.get(channel)))
            .collect()
    }

    /// Write the retail facial-sequence payload. The index is the frame of the
    /// character's facial pose animation. The caller supplies that binding.
    pub fn facial(&self, binding: &[PoseBinding]) -> Result<Vec<u8>, String> {
        if binding.is_empty() {
            return Ok(Vec::new());
        }
        if !(1..=MAX_TICKS).contains(&self.samples.len()) {
            return Err("A facial sequence needs 1 to 32768 ticks.".into());
        }
        let mut frames = BTreeMap::new();
        for entry in binding {
            if entry.frame >= 24
                || !entry.gain.is_finite()
                || Channel::HEAD.contains(&entry.channel)
            {
                return Err("A face binding needs a face control, a finite gain, and a pose frame from 0 to 23.".into());
            }
            if frames.insert(entry.frame, entry).is_some() {
                return Err(format!(
                    "Pose frame {} has more than one face control.",
                    entry.frame
                ));
            }
        }
        let count = frames.keys().last().copied().expect("non-empty binding") + 1;
        let mut bytes = vec![0; 16 + 4 * usize::from(count)];
        bytes[0..2].copy_from_slice(&u16::from(count).to_le_bytes());
        bytes[2..4].copy_from_slice(&0x096c_u16.to_le_bytes());
        bytes[12..16].copy_from_slice(&(1.0 / FPS as f32).to_le_bytes());
        let mut index = 0usize;
        for (frame, entry) in frames {
            let weights: Vec<_> = self
                .samples
                .iter()
                .map(|sample| {
                    (10_000.0 * (sample.track.get(entry.channel) * entry.gain).clamp(0.0, 1.0))
                        .round() as i16
                })
                .collect();
            if weights.iter().all(|&weight| weight == 0) {
                continue;
            }
            let start = index;
            for (tick, &weight) in weights.iter().enumerate() {
                if tick != 0
                    && tick + 1 < weights.len()
                    && weight == weights[tick - 1]
                    && weight == weights[tick + 1]
                {
                    continue;
                }
                bytes.extend_from_slice(&(tick as i16).to_le_bytes());
                bytes.extend_from_slice(&weight.to_le_bytes());
                index += 1;
            }
            let length = i16::try_from(index - start)
                .map_err(|_| "A facial pose has too many keys for the game.")?;
            let start = i16::try_from(start)
                .map_err(|_| "The facial sequence has too many keys for the game.")?;
            let at = 16 + 4 * usize::from(frame);
            bytes[at..at + 2].copy_from_slice(&length.to_le_bytes());
            bytes[at + 2..at + 4].copy_from_slice(&start.to_le_bytes());
        }
        Ok(bytes)
    }
}

/// A negative gain maps a signed control, such as look left, in the
/// opposite direction. Weights written to the game are in 0..=1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoseBinding {
    pub frame: u8,
    pub channel: Channel,
    pub gain: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceTrack {
    Face,
    Words,
    Sound,
    Blend,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlendWeights {
    pub face: f32,
    pub words: f32,
    pub sound: f32,
}

/// A half-open range of 30 Hz ticks on the shared take timeline.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stretch {
    pub from: usize,
    pub to: usize,
    pub source: SourceTrack,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights: Option<BlendWeights>,
}

impl Stretch {
    fn amounts(self) -> [f32; 3] {
        match self.source {
            SourceTrack::Face => [1.0, 0.0, 0.0],
            SourceTrack::Words => [0.0, 1.0, 0.0],
            SourceTrack::Sound => [0.0, 0.0, 1.0],
            SourceTrack::Blend => {
                let weights = self.weights.unwrap_or_default();
                [weights.face, weights.words, weights.sound]
            }
        }
    }

    pub fn uses(self, source: SourceTrack) -> bool {
        match source {
            SourceTrack::Face => self.amounts()[0] > 0.0,
            SourceTrack::Words => self.amounts()[1] > 0.0,
            SourceTrack::Sound => self.amounts()[2] > 0.0,
            SourceTrack::Blend => self.source == SourceTrack::Blend,
        }
    }
}

/// Use the face take as the base. Word and audio stretches replace the
/// mouth only. Gaze, brows, blink and head movement follow the face.
pub fn blend(
    from_face: &Tracks,
    from_words: Option<&[Track]>,
    from_sound: Option<&[Track]>,
    stretches: &[Stretch],
) -> Result<Tracks, String> {
    let len = from_face.samples.len();
    let mut draws = stretches.to_vec();
    draws.sort_unstable_by_key(|stretch| stretch.from);
    let mut result = from_face.clone();
    let mut previous_end = 0;
    for stretch in draws {
        let Stretch { from, to, .. } = stretch;
        if from < previous_end || from >= to || to > len {
            return Err(format!(
                "Stretch {from} to {to} overlaps another stretch or is outside the {len} ticks."
            ));
        }
        previous_end = to;
        let amounts = stretch.amounts();
        let sum: f32 = amounts.iter().sum();
        if sum <= 0.0 || !amounts.iter().all(|weight| (0.0..=1.0).contains(weight)) {
            return Err(
                "A blend needs face, word and sound weights from 0 to 1 with a positive total."
                    .into(),
            );
        }
        let weights = amounts.map(|amount| amount / sum);
        let words = from_words.and_then(|track| track.get(from..to));
        let sound = from_sound.and_then(|track| track.get(from..to));
        if weights[1] > 0.0 && words.is_none() {
            return Err(format!("The words do not cover ticks {from} to {to}."));
        }
        if weights[2] > 0.0 && sound.is_none() {
            return Err(format!("The sound does not cover ticks {from} to {to}."));
        }
        if weights[0] == 1.0 {
            continue;
        }
        for (tick, sample) in result.samples[from..to].iter_mut().enumerate() {
            for channel in Channel::MOUTH {
                let value = weights[0] * sample.track.get(channel)
                    + weights[1] * words.map_or(0.0, |track| track[tick].get(channel))
                    + weights[2] * sound.map_or(0.0, |track| track[tick].get(channel));
                sample.track.set(channel, value);
            }
            if sample.track.get(Channel::Closed) >= 0.5 {
                sample.track.set(Channel::Closed, 1.0);
            }
            sample.enforce_close();
        }
    }
    Ok(result)
}
