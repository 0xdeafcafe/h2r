//! The frame-stage seam (docs/dev/multi-game.md, "Seams"): stages a game
//! crate adds to the frame graph.
//!
//! A game crate implements [`FrameStage`] and the app registers it at
//! startup ([`register`]). Each frame the graph asks every registered
//! stage for the stages it adds ([`FrameStage::plan`], given the frame as
//! a [`FramePlan`]) and places them as its own, by the index of the op
//! each follows, after the particles, the ribbons and the bodies and
//! before the marker skin. A stage plans from the frame's content (a
//! level's state it holds); it is never asked which game a map came from.

use std::sync::RwLock;

use frame_types::{Slot, SlotAt};

use super::{Cameras, guest_rect, last_stages};
use crate::stage::{FrameOp, Stage};

/// The frame a [`FrameStage`] plans against.
pub struct FramePlan<'a> {
    ops: &'a [FrameOp],
    cameras: &'a Cameras,
}

impl FramePlan<'_> {
    /// The frame's first game view that has stages: the index of its last
    /// stage (the op a stage added after the view follows), the view, and
    /// its rect in the game's pixels (left, top, width, height). `None`
    /// when no game view has a stage or its camera is unusable.
    pub fn first_game_view(&self) -> Option<(usize, u8, (u32, u32, u32, u32))> {
        let (i, view) = last_stages(self.ops, Slot::in_game_view).into_iter().next()?;
        let rect = self.cameras.get(view).and_then(|c| guest_rect(&c))?;
        Some((i, view, rect))
    }
}

/// A source of stages for the frame graph, from a game crate.
pub trait FrameStage: Send + Sync {
    /// Who adds the stages, for the log; one registration of a name.
    fn name(&self) -> &'static str;

    /// The stages to add this frame, each as the index of the op it follows,
    /// the slot it takes and the stage; empty when there is nothing to add.
    fn plan(&self, frame: &FramePlan<'_>) -> Vec<(usize, SlotAt, Box<dyn Stage>)>;
}

static STAGES: RwLock<Vec<Box<dyn FrameStage>>> = RwLock::new(Vec::new());

/// Adds `stage` to the sources the frame graph asks each frame. The app
/// calls each game's `register()` once at startup, which calls this; a
/// second registration of a name (a second boot in one process) adds
/// nothing.
pub fn register(stage: Box<dyn FrameStage>) {
    let mut stages = STAGES.write().unwrap_or_else(|e| e.into_inner());
    if stages.iter().all(|s| s.name() != stage.name()) {
        stages.push(stage);
    }
}

/// The stages every registered source adds to `ops`' frame.
pub(super) fn plan(ops: &[FrameOp], cameras: &Cameras) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    let frame = FramePlan { ops, cameras };
    let mut planned = super::exposure::Measure.plan(&frame);
    planned.extend(STAGES.read().unwrap_or_else(|e| e.into_inner()).iter().flat_map(|s| s.plan(&frame)));
    planned
}
