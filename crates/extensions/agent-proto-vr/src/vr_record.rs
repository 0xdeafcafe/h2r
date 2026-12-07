//! `vr.record.*`, `vr.recordings` and `vr.replay*`: the headset's samples
//! kept as they were posted and fed back through the game's own pose path
//! (docs/extensions/agent/agent-api-input.md, "Recording and replay").

use serde::{Deserialize, Serialize};

/// `vr.record.save`: write the ring to a file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrRecordSaveParams {
    /// The file's name (letters, digits, `-`, `_`, `.`); default `vr-<unix seconds>`.
    #[serde(default)]
    pub name: Option<String>,
}

/// One file in the recordings folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrRecordingInfo {
    /// The name `vr.replay` takes.
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub samples: u64,
    pub span_s: f64,
}

/// `vr.recordings`: the files under the cache directory.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrRecordingsReply {
    pub dir: String,
    /// Newest first.
    pub files: Vec<VrRecordingInfo>,
}

/// `vr.replay`: feed a recording back as if the headset posted it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrReplayParams {
    /// A name from `vr.recordings`, or a path.
    pub file: String,
    /// Start and end, seconds from the recording's first sample.
    #[serde(default)]
    pub from_s: Option<f64>,
    #[serde(default)]
    pub to_s: Option<f64>,
    /// Playback rate; default 1.
    #[serde(default)]
    pub speed: Option<f64>,
}

/// What `vr.replay` starts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrReplayReply {
    pub file: String,
    pub samples: u64,
    pub span_s: f64,
    pub speed: f64,
}

/// One game tick's aim error: the hand ray's cast hit against the point the
/// reticle is drawn at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrAimSample {
    /// The newest replayed sample's index when the tick ran.
    pub sample: u64,
    /// Hand-aim tick.
    pub tick: u64,
    /// Seconds into the replay's span.
    pub t_s: f64,
    /// The angle between the hand ray and the reticle's ray, degrees.
    pub error_deg: f32,
    /// Metres between the ray's hit and the reticle's point; null when
    /// either is a miss.
    pub gap_m: Option<f32>,
    /// The reticle's source (`hit`, `assist`, `reach`, `stub`).
    pub source: String,
}

/// The aim error over a replay.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrAimSummary {
    /// Ticks measured.
    pub n: u64,
    pub mean_deg: f32,
    pub max_deg: f32,
    pub mean_gap_m: Option<f32>,
    pub max_gap_m: Option<f32>,
}

/// Where a replay stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrReplayStatus {
    pub playing: bool,
    pub file: Option<String>,
    /// Samples posted, of `total`.
    pub posted: u64,
    pub total: u64,
    /// Samples the game's latch refused.
    pub dropped: u64,
    pub aim: VrAimSummary,
    /// `vr.replay.stop` fills these with every tick measured; `vr.record.status`
    /// leaves them empty.
    #[serde(default)]
    pub samples: Vec<VrAimSample>,
}

/// `vr.record.status`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrRecordStatus {
    /// Samples are being kept (always, while a headset has posted).
    pub recording: bool,
    pub samples: u64,
    /// The ring's span in seconds; it keeps the last `ring_s`.
    pub span_s: f64,
    pub ring_s: f64,
    /// Newest sample's hand-aim tick.
    pub tick: u64,
    pub dir: String,
    pub replay: VrReplayStatus,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_params_refuse_unknown_fields() {
        let p: VrReplayParams = serde_json::from_value(serde_json::json!({"file": "a", "speed": 2.0})).unwrap();
        assert_eq!((p.file.as_str(), p.speed, p.from_s), ("a", Some(2.0), None));
        assert!(serde_json::from_value::<VrReplayParams>(serde_json::json!({"file": "a", "x": 1})).is_err());
        assert!(serde_json::from_value::<VrReplayParams>(serde_json::json!({})).is_err());
    }
}
