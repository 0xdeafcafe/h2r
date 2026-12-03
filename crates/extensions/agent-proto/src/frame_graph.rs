//! FrameScene pass graph diagnostics shared by the renderer and agent clients.

mod vibey;
pub use vibey::{VibeyPass, VibeyPassName, VibeyReport};

use serde::{Deserialize, Serialize};

use crate::{CaptureLighting, CaptureOptions};

/// Which recorder to arm or read with `render.frame`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Display,
    Private,
}

/// A graph pass can span slots when their attachments stay bound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassSlot {
    pub view: u8,
    pub slot: String,
}

/// A completed graph recording. Counts describe the graph's attachment runs
/// and commands, independent of backend pass merging or GPU timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameGraphStats {
    pub map_epoch: u64,
    pub frame: u64,
    pub tick: u32,
    pub present: u64,
    pub scene_hash: String,
    pub lighting: CaptureLighting,
    /// The Graphics rows the frame was drawn with (docs/rewrites/native-render/post/graphics-options.md).
    #[serde(default)]
    pub options: CaptureOptions,
    /// Work submitted by the four Vibey lighting stages on this graph draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibey: Option<VibeyReport>,
    pub passes: usize,
    pub draws: u64,
    pub clears: u64,
    pub copies: u64,
    /// GfxBackend deltas for the draw, including the cost of requested snapshots.
    pub render_passes: u64,
    pub backend_draws: u64,
    pub submits: u64,
    /// The GPU time of each stage, from an earlier frame's timestamp queries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuTimes>,
}

/// Backend counters for the most recent native presentation. Available
/// without arming the recorder or walking its per-draw state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayStats {
    pub map_epoch: u64,
    pub frame: u64,
    pub tick: u32,
    pub present: u64,
    pub lighting: CaptureLighting,
    /// The Graphics rows the frame was drawn with (docs/rewrites/native-render/post/graphics-options.md).
    #[serde(default)]
    pub options: CaptureOptions,
    /// Work submitted by the four Vibey lighting stages on this graph draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibey: Option<VibeyReport>,
    pub render_passes: u64,
    pub backend_draws: u64,
    pub submits: u64,    /// The GPU time of each stage, from an earlier frame's timestamp queries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuTimes>,
}

/// GPU time per frame-graph stage (docs/extensions/agent/agent-api-render.md,
/// "GPU time per stage"). The queries are read a few frames after the frame
/// they timed, so `measured_frame` and `frames_late` say which frame this is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuTimes {
    /// `timed`: `stages` are measurements. `no timestamps`: the adapter has
    /// none, `reason` says which feature is missing. `pending`: no timed
    /// frame has been read back yet. `unarmed`: timing is off.
    pub status: GpuTimingStatus,
    /// Why there is nothing to report, for `no timestamps` and `pending`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The timed frame's draw number (the renderer's own count of draws).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_frame: Option<u64>,
    /// How many draws before this one the timed frame was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames_late: Option<u64>,
    /// Sum of the measured stages, in microseconds.
    #[serde(default)]
    pub total_us: u64,
    /// Frames not timed since the renderer started because every query slot
    /// was still in flight.
    #[serde(default)]
    pub skipped_frames: u64,
    /// Each stage in the order the walk ran it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<StageGpuTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuTimingStatus {
    #[serde(rename = "timed")]
    Timed,
    #[serde(rename = "no timestamps")]
    NoTimestamps,
    #[serde(rename = "pending")]
    Pending,
    /// Timing is off: `profile.gpu` arms it for its window.
    #[serde(rename = "unarmed")]
    Unarmed,
}

/// One stage's GPU time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageGpuTime {
    pub view: u8,
    pub slot: String,
    pub stage: String,
    /// Microseconds from the stage's first GPU work to its last; absent when
    /// `reason` says it could not be timed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub us: Option<u64>,
    /// Microseconds it adds to the frame: its passes after the passes ahead
    /// of them ended (a tile GPU overlaps `us` with the stages before it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_us: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
