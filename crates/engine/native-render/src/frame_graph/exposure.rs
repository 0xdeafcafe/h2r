//! The luminance measure in the frame graph (docs/engine/native-render/
//! lighting/adaptive-exposure.md): while a world has installed a [`Live`]
//! ([`crate::exposure::live`]: a game's own exposure, or Dynamic's
//! adaptive one), the first game view gets one stage after its last, past
//! the transparents and before the overlay (the HUD). The stage reads back
//! what the GPU finished, then reduces the view's part of the frame to the
//! grid of mean luminance ([`crate::exposure::Reducer`]). With none
//! installed (Retail) it plans nothing.
//!
//! The engine's own frame source: [`super::game_stages`] asks it beside
//! the games'.

use std::sync::Arc;

use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use super::game_stages::{FramePlan, FrameStage};
use super::{nothing, texel_viewport};
use crate::exposure::Live;
use crate::program::ViewInputs;
use crate::stage::{Stage, StageWork};

/// The measure of the frame's first game view; it plans no stage while no
/// [`Live`] is installed.
pub struct Measure;

impl FrameStage for Measure {
    fn name(&self) -> &'static str {
        "exposure"
    }

    /// The measure stage of the frame's first game view, by the index of
    /// the op it follows; empty while no Live is installed.
    fn plan(&self, frame: &FramePlan<'_>) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
        let Some(live) = crate::exposure::live() else {
            return Vec::new();
        };
        let Some((i, view, rect)) = frame.first_game_view() else {
            return Vec::new();
        };
        vec![(i, SlotAt { slot: Slot::AfterPost, view }, Box::new(MeasureStage { live, rect }) as Box<dyn Stage>)]
    }
}

/// One frame's measure.
struct MeasureStage {
    live: Arc<Live>,
    /// The view's rect in the game's pixels.
    rect: (u32, u32, u32, u32),
}

impl Stage for MeasureStage {
    fn name(&self) -> &'static str {
        "exposure"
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
