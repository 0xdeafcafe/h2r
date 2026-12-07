//! `profile.gpu`'s params and answer (docs/extensions/agent/agent-api-render.md,
//! "`profile.gpu`").

use agent_proto::At;
use serde::{Deserialize, Serialize};

/// `profile.gpu`: GPU time per frame-graph stage over a window, by game
/// ticks or wall time (one of them), from the renderer's timestamp
/// queries (docs/extensions/agent/agent-api-render.md, "`profile.gpu`").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GpuProfileParams {
    /// Game ticks to time (1 to 36000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<u64>,
    /// Milliseconds to time (1 to 600000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// A frame whose GPU span is longer than this is a spike (default 16.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_ms: Option<f64>,
    /// List at most this many spikes, worst first (default 10, at most 500).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spikes: Option<usize>,
    /// Each stage's passes too, by label.
    #[serde(default)]
    pub passes: bool,
    /// Whose frames: the display's (default), private captures', or both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<GpuFrameSource>,
}

impl GpuProfileParams {
    pub const MAX_TICKS: u64 = 36_000;
    pub const MAX_MS: u64 = 600_000;
    pub const DEFAULT_BUDGET_MS: f64 = 16.7;
    pub const DEFAULT_SPIKES: usize = 10;
    pub const MAX_SPIKES: usize = 500;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuFrameSource {
    #[default]
    Display,
    Private,
    All,
}

/// Microseconds over the frames of a window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct UsStats {
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

/// The adapter the renderer times on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuAdapter {
    pub name: String,
    pub backend: String,
    /// `TIMESTAMP_QUERY`: a pass's first and last timestamp.
    pub pass_timestamps: bool,
    /// `TIMESTAMP_QUERY_INSIDE_ENCODERS`: timestamps between commands
    /// (absent on Apple silicon: work outside passes is not timed there).
    pub encoder_timestamps: bool,
    pub period_ns: f32,
}

/// One stage's GPU time over the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuStageRow {
    pub view: u8,
    pub slot: String,
    pub stage: String,
    /// Drawn under a mirrored view (a water reflection).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
    /// Frames it was measured in.
    pub frames: usize,
    /// Its own time (what it adds to the frame after the passes ahead of
    /// it end) summed over the window and divided by every frame of the
    /// window: what it costs a frame on average. Rows are sorted by it.
    pub per_frame_us: f64,
    /// `per_frame_us` as a percentage of the mean frame span.
    pub share_pct: f64,
    /// Its own time per frame it ran in (a stage that runs twice in a
    /// frame sums).
    pub us: UsStats,
    /// Its first pass's start to its last pass's end per frame it ran in.
    /// A tile GPU starts a pass's vertex work while the passes ahead of it
    /// still run, so this overlaps other stages.
    pub span_us: UsStats,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passes: Vec<GpuPassRow>,
}

/// One pass label of a stage over the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuPassRow {
    pub label: String,
    /// Passes with this label per frame the stage ran in.
    pub count: f64,
    /// Own time, as the stage's.
    pub per_frame_us: f64,
    /// Per frame it ran in, its passes' own time summed.
    pub us: UsStats,
    /// Start to end, summed over its passes, over every frame of the window.
    pub span_per_frame_us: f64,
}

/// Work that was recorded but has no time, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuUnmeasured {
    pub view: u8,
    pub slot: String,
    pub stage: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
    pub reason: String,
    /// Frames it went untimed in.
    pub frames: usize,
}

/// A frame whose GPU span went over the budget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuSpike {
    /// The renderer's draw number.
    pub frame: u64,
    pub source: String,
    pub gpu_us: f64,
    pub covered_us: f64,
    /// Its costliest stages, `view/slot/stage`, most time first.
    pub top: Vec<GpuSpikePart>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuSpikePart {
    pub stage: String,
    pub us: f64,
}

/// What a window's timed frames say.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuProfileStats {
    pub source: GpuFrameSource,
    /// Timed frames of that source in the window.
    pub frames: usize,
    /// The frame's first timestamp to its last.
    pub frame_gpu_us: UsStats,
    /// Of the span, the time stamped passes account for (the stages' own
    /// times summed), and the rest: work no pass stamped (copies, clears on
    /// Metal) or the GPU idle, waiting for the next submit.
    pub covered_us: UsStats,
    pub uncovered_us: UsStats,
    pub stages: Vec<GpuStageRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmeasured: Vec<GpuUnmeasured>,
    pub budget_ms: f64,
    pub over_budget: usize,
    pub spikes: Vec<GpuSpike>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuProfile {
    pub at: At,
    /// Game ticks the window spanned.
    pub ticks: u64,
    /// False when a window by ticks ran out of time (600 s) first.
    pub complete: bool,
    pub adapter: GpuAdapter,
    /// Timed frames the history dropped before the agent read them, and
    /// draws that went untimed because every query set was in flight.
    pub dropped: u64,
    pub skipped: u64,
    #[serde(flatten)]
    pub stats: GpuProfileStats,
    /// Every frame's stages and passes as CSV rows.
    pub csv: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::{Boundary, Phase};
    use serde_json::json;

    #[test]
    fn gpu_profile_params_read_their_fields_and_refuse_unknown_ones() {
        let p: GpuProfileParams =
            serde_json::from_value(json!({"ticks": 900, "spikes": 20, "passes": true, "source": "all"})).unwrap();
        assert_eq!((p.ticks, p.ms, p.spikes, p.passes, p.source), (Some(900), None, Some(20), true, Some(GpuFrameSource::All)));
        let p: GpuProfileParams = serde_json::from_value(json!({"ms": 2000, "budget_ms": 8.3})).unwrap();
        assert_eq!((p.ms, p.budget_ms, p.passes, p.source), (Some(2000), Some(8.3), false, None));
        assert!(serde_json::from_value::<GpuProfileParams>(json!({"ticks": 1, "pass": true})).is_err());
        assert!(serde_json::from_value::<GpuProfileParams>(json!({"source": "window"})).is_err());
    }

    #[test]
    fn a_gpu_profile_flattens_its_stats_and_leaves_out_empty_rows() {
        let row = GpuStageRow {
            view: 0,
            slot: "opaque".into(),
            stage: "world".into(),
            mirrored: false,
            frames: 3,
            per_frame_us: 900.0,
            share_pct: 45.0,
            us: UsStats { mean: 900.0, p50: 880.0, p95: 990.0, p99: 990.0, max: 990.0 },
            span_us: UsStats { mean: 1200.0, p50: 1100.0, p95: 1300.0, p99: 1300.0, max: 1300.0 },
            passes: Vec::new(),
        };
        let g = GpuProfile {
            at: At {
                tick: Some(5),
                ticks: 5,
                activation: 1,
                map_ticks: 5,
                present: 9,
                map: None,
                mode: None,
                bsp: None,
                phase: Phase::Gameplay,
                paused: false,
                boundary: Boundary::Tick,
            },
            ticks: 30,
            complete: true,
            adapter: GpuAdapter { name: "Apple M3".into(), backend: "Metal".into(), pass_timestamps: true, ..Default::default() },
            dropped: 0,
            skipped: 1,
            stats: GpuProfileStats { frames: 3, stages: vec![row], budget_ms: 16.7, ..Default::default() },
            csv: "/tmp/gpu.csv".into(),
        };
        let v = serde_json::to_value(&g).unwrap();
        assert_eq!(v["frames"], 3);
        assert_eq!(v["source"], "display");
        assert_eq!(v["adapter"]["encoder_timestamps"], false);
        assert!(v["stages"][0].get("mirrored").is_none() && v["stages"][0].get("passes").is_none());
        assert!(v.get("unmeasured").is_none());
        let back: GpuProfile = serde_json::from_value(v).unwrap();
        assert_eq!(back, g);
    }
}
