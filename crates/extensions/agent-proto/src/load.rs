//! `load.timeline`: level loads as the agent saw them
//! (docs/extensions/agent/agent-api.md, phase 5).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::At;

/// `load.timeline`: the last loads, newest last.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadParams {
    /// At most this many (default 8, at most [`LoadParams::KEEP`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<usize>,
}

impl LoadParams {
    pub const DEFAULT: usize = 8;
    /// Loads kept.
    pub const KEEP: usize = 32;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loads {
    pub at: At,
    pub loads: Vec<LoadRecord>,
    /// A stall going on now (no tick for 500 ms), so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<LoadRecord>,
    /// Frame stats were off: segments have times but no counts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_frame_stats: bool,
    /// The launch so far: every timed step and mark since the process's
    /// start, whether or not the game has ticked. A game held at rest
    /// (`--editor-hold`) never ticks, so its `boot` load never closes and
    /// this is where its launch reads (docs/apps/studio/game-view.md, "The
    /// game at rest").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<LaunchTimeline>,
}

/// The launch's steps up to now (`timeline::launch`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LaunchTimeline {
    /// Ms from the process's start to this answer.
    pub now_ms: f64,
    /// Steps and marks, in the order they began. A mark has `ms` 0.
    pub steps: Vec<LaunchStep>,
}

/// One load: the game stopped ticking (or changed map or BSP), then ticked
/// again and settled.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LoadRecord {
    /// `boot` (start to first tick), `map` (the map changed), `bsp` (the
    /// BSP changed), or `stall` (no tick for 500 ms, same map and BSP).
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_bsp: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bsp: Option<u32>,
    /// The present count when the stall ended (the first tick after it).
    pub present: u64,
    /// From the last tick before to the first after; then the settle.
    pub stall_ms: f64,
    pub settle_ms: f64,
    /// It reached [`LoadRecord::SETTLE_TICKS`] ticks without another load.
    pub settled: bool,
    /// `stall`, then `settle` (the first ticks after it), each with what
    /// the frames in it counted.
    pub segments: Vec<LoadSegment>,
    /// `boot` only: ms from the process's start (`main`) to the first
    /// tick, the whole launch (`stall_ms` starts when the agent does).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_ms: Option<f64>,
    /// `boot` only: the launch's timed steps before the first tick
    /// (`timeline::launch`), in the order they began.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch_steps: Vec<LaunchStep>,
}

/// One launch step: when it began after the process's start, and how long
/// it took (0 for an instant).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LaunchStep {
    pub name: String,
    pub at_ms: f64,
    pub ms: f64,
}

impl LoadRecord {
    /// Ticks after the stall that count as settling in.
    pub const SETTLE_TICKS: u64 = 30;
}

/// Per native set, the ms from the start of the map load's sets wait to
/// the set turning resident (`null` until it has, or with no work).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetsMs {
    pub world: Option<u64>,
    pub objects: Option<u64>,
    pub lights: Option<u64>,
    pub post: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LoadSegment {
    pub name: String,
    pub ms: f64,
    /// Frames presented in it.
    pub frames: u64,
    /// Each frame-stats phase it spent time in, ms (`cpu`, `gpu-wait`, …).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub phases_ms: BTreeMap<String, f64>,
    /// Each counter it counted (`read_bytes`, `uploads`, `shaders`,
    /// `pipelines`, …).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counts: BTreeMap<String, u64>,
    /// The `stall` segment: when each native set turned resident in the
    /// last map load, and the ms `map_load::finish` waited in all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sets_ms: Option<SetsMs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_wait_ms: Option<u64>,
}
