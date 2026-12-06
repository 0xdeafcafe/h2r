//! Watching one walk of the frame graph (docs/extensions/agent/agent-api-render.md,
//! "`render.frame`"). A [`Frame`](crate::Frame) may carry an [`Observe`]:
//! the walk makes its [`WalkObserver`] from the frame's scene and the
//! launch's lighting, tells it each run of work on one pair of attachments
//! (a pass), its slots, stages, draws, clears and copies, offers it the
//! colour of each pass as the pass ends, and hands it the report when
//! everything is submitted. The observer lives in the host (the agent's
//! recorder); this crate knows none of it.

use std::sync::Arc;

use frame_scene::SceneId;
use frame_types::TargetRef;

use super::FrameReport;
use crate::options::RenderOptions;

/// What the render thread makes the frame's observer with, once, when it
/// first draws the frame.
pub type Observe = Box<dyn FnOnce(SceneId, RenderOptions) -> Box<dyn WalkObserver> + Send>;

/// One draw a stage submitted.
pub struct DrawNote {
    /// The stage that made it.
    pub stage: &'static str,
    /// The colour target as `1280x960 Rgba8Unorm`.
    pub target: String,
    /// The packet's shader, primitive, counts, blend and depth state. Empty
    /// for a stage that encodes its own commands (it reports only a count).
    pub summary: gfx::DrawSummary,
    /// The view's constant block the stage was given (`c[0]`..), one
    /// allocation per stage.
    pub constants: Option<Arc<[[f32; 4]]>>,
    /// The targets the stage samples in place (`Stage::samples`), in its
    /// order: what the draw's engine-texture stages are bound to.
    pub samples: Arc<[TargetRef]>,
}

/// The pixels of a pass's colour, tightly packed RGBA8 rows.
pub struct Snapshot {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

/// What the walk tells its observer, in order.
pub trait WalkObserver {
    /// Whether the per-pass calls are wanted. `false` leaves only
    /// [`complete`](Self::complete) (the walk then builds no notes).
    fn recording(&self) -> bool;
    /// A new run of work on these attachments begins.
    fn pass(&mut self, colour: TargetRef, depth: TargetRef);
    /// The slot of the next stage's work, in a run.
    fn slot(&mut self, view: u8, slot: &'static str);
    fn stage(&mut self, name: &'static str);
    fn draw(&mut self, draw: &DrawNote);
    fn clear(&mut self);
    fn copy(&mut self, from: TargetRef, to: TargetRef);
    /// Pass `index` ended. `read` submits what is recorded and reads the
    /// pass's colour back; call it only for a pass that is wanted.
    fn snapshot(&mut self, index: usize, read: &mut dyn FnMut() -> Result<Snapshot, String>);
    /// The newest stage times the GPU has handed back (a few frames old, or
    /// why there are none) and the frames that went untimed, told once
    /// before [`complete`](Self::complete) whether or not the observer is
    /// recording.
    fn gpu_times(&mut self, _timing: &gfx::timing::Timing, _skipped: u64) {}
    /// Everything is submitted. `scene_hash` is the scene's summary hash.
    fn complete(self: Box<Self>, report: &FrameReport, scene_hash: u64);
}
