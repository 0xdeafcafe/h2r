//! The agent API's `vr.*` wire types and method names
//! (docs/extensions/agent/agent-api.md, "Protocol crates";
//! docs/extensions/game/vr-head-look.md).
//!
//! Its own crate so a new `vr.*` method rebuilds only what speaks the VR
//! protocol: `game-vr`, which answers these methods, the crates above
//! it, and the clients (`h2 agent`, Studio, `h2 lab`). The grip
//! (`vr.grip*`) and the headset dialog (`vr.headset*`, which
//! `game-core`'s dialog answers) stay in `agent-proto`.
//!
//! - [`method`]: the `vr.*` names.
//! - [`vr_record`]: the headset sample ring and its replays.
//! - [`wide`]: the wide shot's projections, cube and head axes.

mod fit;
mod frames;
mod measure;
mod perf;
mod vr;
mod vr_body;
pub mod vr_record;
pub mod wide;

pub use fit::*;
pub use frames::*;
pub use measure::*;
pub use perf::*;
pub use vr::*;
pub use vr_body::*;
pub use wide::{Lens, Projection};
pub use vr_record::{
    VrAimSample, VrAimSummary, VrRecordSaveParams, VrRecordStatus, VrRecordingInfo, VrRecordingsReply, VrReplayParams,
    VrReplayReply, VrReplayStatus,
};

/// The `vr.*` method names. `session.methods` lists the ones the game
/// registered.
pub mod method {
    /// The headset's hands and pad as the game holds them
    /// ([`crate::VrHandsReply`]).
    pub const VR_HANDS: &str = "vr.hands";
    /// Inject hands and a pad as if the headset had posted them, or forget
    /// them ([`crate::VrHandsSetParams`]).
    pub const VR_HANDS_SET: &str = "vr.hands.set";
    /// Post a whole headset sample: head, eyes, hands and pad
    /// ([`crate::VrPoseSetParams`]).
    pub const VR_POSE_SET: &str = "vr.pose.set";
    /// The headset sample ring's state and the replay's ([`crate::VrRecordStatus`]).
    pub const VR_RECORD_STATUS: &str = "vr.record.status";
    /// Save the ring to a file ([`crate::VrRecordSaveParams`], [`crate::VrRecordingInfo`]).
    pub const VR_RECORD_SAVE: &str = "vr.record.save";
    /// The saved recordings ([`crate::VrRecordingsReply`]).
    pub const VR_RECORDINGS: &str = "vr.recordings";
    /// Feed a recording through the pose path ([`crate::VrReplayParams`], [`crate::VrReplayReply`]).
    pub const VR_REPLAY: &str = "vr.replay";
    /// Stop a replay and read its aim error ([`crate::VrReplayStatus`]).
    pub const VR_REPLAY_STOP: &str = "vr.replay.stop";
    /// The eye targets as a PNG ([`crate::VrCaptureParams`]).
    pub const VR_CAPTURE: &str = "vr.capture";
    /// Whether the player's left hand moves the gun in the right one, and
    /// what it did ([`crate::VrFitParams`], [`crate::VrFitReply`]).
    pub const VR_FIT: &str = "vr.fit";
    /// What hand aim decided and how the eyes and gun were drawn
    /// ([`crate::VrRigParams`], [`crate::VrRigReply`]).
    pub const VR_RIG: &str = "vr.rig";
    /// The VR own body as the newest first-person extract posed and drew
    /// it ([`crate::VrBodyReply`]).
    pub const VR_BODY: &str = "vr.body";
    /// The ring of recent two-eye draws: pose, eyes, cull camera and counts
    /// ([`crate::VrCullSnapshotParams`], [`crate::VrCullSnapshotReply`]).
    pub const VR_CULL_SNAPSHOT: &str = "vr.cull_snapshot";
    /// The VR world scale ([`crate::VrScaleReply`]).
    pub const VR_SCALE: &str = "vr.scale";
    /// Set the VR world scale, clamped to 0.5 to 2 ([`crate::VrScaleSetParams`]).
    pub const VR_SCALE_SET: &str = "vr.scale.set";
    /// The VR tuning in force (`vr_tuning::VrTuning` as JSON).
    pub const VR_TUNING: &str = "vr.tuning";
    /// Change the VR tuning while the game runs: `{tuning}` (fields left out
    /// keep their defaults) or `{reset: true}`.
    pub const VR_TUNING_SET: &str = "vr.tuning.set";
    /// Open the running game's headset service and the stereo eyes, with no
    /// restart ([`crate::VrStreamStartParams`], [`crate::VrStreamStatus`]).
    pub const VR_STREAM_START: &str = "vr.stream.start";
    /// The headset service's state ([`crate::VrStreamStatus`]).
    pub const VR_STREAM_STATUS: &str = "vr.stream.status";
    /// Recent completed pose-to-picture timing windows ([`crate::VrStreamMetricsParams`], [`crate::VrStreamMetricsReply`]).
    pub const VR_STREAM_METRICS: &str = "vr.stream.metrics";
    /// Each eye frame by itself, pose to panel ([`crate::VrStreamFramesParams`], [`crate::VrStreamFramesReply`]).
    pub const VR_STREAM_FRAMES: &str = "vr.stream.frames";
    /// Run the whole stream into a stand-in for the headset, for some
    /// seconds ([`crate::VrStreamMeasureParams`], [`crate::VrStreamMeasureReply`]).
    pub const VR_STREAM_MEASURE: &str = "vr.stream.measure";
    /// Close the headset service, release the headset's input and end its streams.
    pub const VR_STREAM_STOP: &str = "vr.stream.stop";
    /// The Quest app's own controls on the game: pause and resume the game,
    /// the stream quality preset, back to the flat screen (`{op, quality?}`;
    /// docs/extensions/agent/agent-api-input.md, "vr.app").
    pub const VR_APP: &str = "vr.app";
    pub const VR_PROJECTION: &str = "vr.projection";
    pub const VR_PROJECTION_SET: &str = "vr.projection.set";
    pub const VR_PROJECTION_RELOAD: &str = "vr.projection.reload";
    pub const VR_PROJECTION_REVERT: &str = "vr.projection.revert";
}
