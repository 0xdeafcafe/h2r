//! How a model preview puts a stage in the frame without naming the render
//! glue (docs/dev/crate-structure.md, "The game crate split"): a typed stage
//! at its slot of the guest view the frame step is in, and encoder commands
//! as stage work. `native_targets_glue` re-exports both at its old path.

use guest_layout::memory::GuestMemory;
use frame_types::{Slot, SlotAt};
use native_render::{FrameOp, Stage, StageWork, frame_builder};

/// `stage` at `slot` of the guest view the frame step is in
/// (`engine::render_loop::occlusion::guest::VIEW_INDEX`, 0 outside one).
pub fn push(mem: &dyn GuestMemory, slot: Slot, stage: impl Stage + 'static) {
    let view = mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX).map_or(0, |v| u8::try_from(render_bridge::one_frame::scene_view(v)).unwrap_or(0));
    frame_builder().push(FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(stage) });
}

/// Commands for the frame's encoder as stage work: one range, one draw in
/// one pass. `commands` runs twice (once under validation, once for real),
/// so it records only.
pub fn encoded(commands: impl Fn(&mut wgpu::CommandEncoder) + Send + 'static) -> StageWork {
    StageWork::Encoded(gfx::external::ExternalEncoded { ranges: 1, draws: 1, passes: 1, commands: Box::new(commands) })
}
