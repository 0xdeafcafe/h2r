//! Halo 3's luminance measure in the frame graph (docs/tools/h3/materials.md,
//! "Exposure"): while a level of Halo 3 materials is drawn
//! ([`crate::h3::exposure::live`]), the first game view gets one stage
//! after its last, past the transparents and before the overlay (the
//! HUD), as retail measures its frame before the HUD (0x82184298 runs the
//! measure from the bloom's downsample). The stage reads back what the
//! GPU finished, then reduces the view's part of the frame to the grid
//! of mean luminance ([`crate::h3::exposure::Reducer`]).

use std::sync::Arc;

use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, guest_rect, last_stages, nothing, texel_viewport};
use crate::h3::exposure::Live;
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};

/// The measure stage of the frame's first game view, by the index of the
/// op it follows; empty while no H3 level draws.
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    let Some(live) = crate::h3::exposure::live() else {
        return Vec::new();
    };
    let Some((i, view)) = last_stages(ops, Slot::in_game_view).into_iter().next() else {
        return Vec::new();
    };
    let Some(rect) = cameras.get(view).and_then(|c| guest_rect(&c)) else {
        return Vec::new();
    };
    vec![(i, SlotAt { slot: Slot::AfterPost, view }, Box::new(MeasureStage { live, rect }) as Box<dyn Stage>)]
}

/// One frame's measure.
struct MeasureStage {
    live: Arc<Live>,
    /// The view's rect in the game's pixels.
    rect: (u32, u32, u32, u32),
}

impl Stage for MeasureStage {
    fn name(&self) -> &'static str {
        "h3 exposure"
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(self.encode_on(t).unwrap_or_else(nothing))
    }
}

impl MeasureStage {
    fn encode_on(&self, t: &ExternalAttachments) -> Option<ExternalEncoded> {
        // A layered (stereo) frame is not measured: the reduction reads a
        // 2D view.
        if crate::program::drawing_multiview() {
            return None;
        }
        let [x, y, w, h] = texel_viewport(self.rect, t.size);
        let clamp = |v: f32, most: u32| (v.max(0.0) as u32).min(most);
        let (x0, y0) = (clamp(x, t.size.0), clamp(y, t.size.1));
        let (x1, y1) = (clamp(x + w, t.size.0), clamp(y + h, t.size.1));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let commands = self.live.with_reducer(&t.device, |r| {
            if let Some(grid) = r.harvest() {
                self.live.take_grid(&grid);
            }
            r.record(&t.queue, &t.color, [x0, y0, x1 - x0, y1 - y0])
        })?;
        Some(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands })
    }
}
