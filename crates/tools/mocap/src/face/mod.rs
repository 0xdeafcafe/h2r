//! Portable face measurements and 30 Hz performance tracks.

mod measure;
mod solve;
mod tracks;

pub use measure::{Calibration, Live, Overlay};
pub use solve::{AudioCue, Clean, Sample, clean};
pub use tracks::{
    BlendWeights, Channel, PoseBinding, SourceTrack, Stretch, Track, Tracks, blend, head_rotation,
};

use serde::{Deserialize, Serialize};

use crate::Source;

/// Both coordinates use a top-left origin, with X to the picture's right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub picture: [f32; 2],
    pub face: [f32; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub points: Vec<Point>,
    /// Group visibility estimate in 0..=1.
    pub confidence: f32,
    /// Vision's raw per-point placement estimates, when available.
    pub precision: Vec<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Landmarks {
    pub all: Region,
    pub contour: Region,
    pub inner_lips: Region,
    pub outer_lips: Region,
    /// The subject's left and right.
    pub eyes: [Region; 2],
    pub brows: [Region; 2],
    pub pupils: [Region; 2],
    pub nose: Region,
    pub nose_crest: Region,
    pub median_line: Region,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceFrame {
    pub time: f64,
    /// Left, top, width, height in the upright picture.
    pub bounds: [f32; 4],
    pub aspect: f32,
    /// Vision's roll, yaw and pitch, in radians. An unavailable angle is absent.
    pub angles: [Option<f32>; 3],
    pub points: Landmarks,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Audio {
    /// Seconds on the same timeline as the face.
    pub time: f64,
    pub rate: u32,
    pub pcm: Vec<i16>,
}

/// A video sample exists even if Vision could not see a face.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub time: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    pub face: Option<FaceFrame>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceTake {
    pub source: Source,
    pub observations: Vec<Observation>,
    pub audio: Vec<Audio>,
}

impl FaceTake {
    /// End of the last picture on the source clock. Live buffers may
    /// omit their duration, so use the nearest observed frame interval.
    pub fn end_time(&self) -> Option<f64> {
        let last = self.observations.last()?;
        let interval = self
            .observations
            .iter()
            .rev()
            .skip(1)
            .map(|before| last.time - before.time)
            .find(|delta| *delta > 0.0 && *delta <= 0.25);
        let duration = last
            .duration
            .filter(|duration| duration.is_finite() && *duration > 0.0);
        Some(last.time + duration.or(interval).unwrap_or(1.0 / f64::from(crate::FPS)))
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        rmp_serde::to_vec_named(self).map_err(|why| why.to_string())
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        rmp_serde::from_slice(bytes).map_err(|why| why.to_string())
    }

    /// The captured mono voice at its original sample rate. PTS gaps are
    /// silence. Samples before `start` and after `end` are trimmed.
    pub fn voice(&self, start: f64, end: f64) -> Result<Option<(u32, Vec<i16>)>, String> {
        let Some(first) = self.audio.first() else {
            return Ok(None);
        };
        let rate = first.rate;
        if !(1..=192_000).contains(&rate) || !start.is_finite() || !end.is_finite() || end <= start
        {
            return Err("The voice needs a sample rate and a positive time range.".into());
        }
        let count = ((end - start) * f64::from(rate)).round();
        if count > 1100.0 * f64::from(rate) {
            return Err("The recorded voice is longer than a game take.".into());
        }
        let mut pcm = vec![0; count as usize];
        let mut overlaps = false;
        for chunk in &self.audio {
            if chunk.rate != rate || !chunk.time.is_finite() {
                return Err(
                    "The recorded voice changes format or has an invalid timestamp.".into(),
                );
            }
            let at = ((chunk.time - start) * f64::from(rate)).round() as i64;
            let skip = (at.saturating_neg().max(0) as usize).min(chunk.pcm.len());
            let to = ((at.max(0)) as usize).min(pcm.len());
            let len = (pcm.len() - to).min(chunk.pcm.len() - skip);
            pcm[to..to + len].copy_from_slice(&chunk.pcm[skip..skip + len]);
            overlaps |= len > 0;
        }
        Ok(overlaps.then_some((rate, pcm)))
    }
}
