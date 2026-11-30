//! `gfx::timing` through the frame graph (docs/rewrites/native-render/post/graphics-options.md,
//! "Slices" 2): per-stage GPU times, read a few frames late.

use frame_types::{Slot, SlotAt, TargetRef};
use gfx::GfxContext;
use gfx::external::{ExternalAttachments, ExternalEncoded};
use gfx::timing::{RING, Support, Timing};
use native_render::program::ViewInputs;
use native_render::{FrameOp, Renderer, Stage, StageWork};

use super::frame_graph::{clear, frame};

/// A stage that encodes its own commands: it copies `bytes` of buffer
/// eight times, so its GPU time is above the timestamp's resolution.
struct Copies {
    name: &'static str,
    bytes: u64,
}

impl Stage for Copies {
    fn name(&self) -> &'static str {
        self.name
    }
    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let make = |usage| {
            t.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("timing probe"),
                size: self.bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let from = make(wgpu::BufferUsages::COPY_SRC);
        let to = make(wgpu::BufferUsages::COPY_DST);
        let bytes = self.bytes;
        StageWork::Encoded(ExternalEncoded {
            ranges: 0,
            draws: 0,
            passes: 0,
            commands: Box::new(move |encoder| {
                for _ in 0..8 {
                    encoder.copy_buffer_to_buffer(&from, 0, &to, 0, bytes);
                }
            }),
        })
    }
}

fn two_stages() -> native_render::Frame {
    let at = SlotAt { slot: Slot::Outside, view: 0 };
    frame(vec![
        FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
        clear([0.0, 0.0, 0.0, 1.0]),
        FrameOp::Stage { slot: at, stage: Box::new(Copies { name: "first", bytes: 32 << 20 }) },
        FrameOp::Stage { slot: at, stage: Box::new(Copies { name: "second", bytes: 32 << 20 }) },
    ])
}

/// Two stages of one frame give two nonzero times, in the order the walk
/// ran them, read a few frames late. An adapter without encoder timestamps
/// names the missing feature for each stage, or says it has no timestamps;
/// it never reports a zero.
#[test]
fn two_stages_give_two_ordered_nonzero_gpu_times() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let device = ctx.device.clone();
    let support = Support::from_features(device.features());
    let mut renderer = Renderer::new(ctx, (64, 48));
    if !support.in_encoders {
        for _ in 0..(RING + 2) {
            renderer.draw(&mut two_stages(), None);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        match renderer.gpu_timing() {
            Timing::NoTimestamps(why) => assert!(why.contains("TIMESTAMP_QUERY"), "{why}"),
            Timing::Pending => assert!(support.in_passes_bounds, "pending only where there are timestamps"),
            Timing::Measured(t) => assert!(t.stages.iter().all(|s| s.nanos.is_err()), "never a zero"),
        }
        return;
    }
    // Each draw collects what the draws before it timed; the device is
    // drained between draws so the readback maps are complete.
    let mut timed = None;
    for _ in 0..8 {
        renderer.draw(&mut two_stages(), None);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        if let Timing::Measured(t) = renderer.gpu_timing() {
            timed = Some(t);
            break;
        }
    }
    let t = timed.expect("a timed frame is read back within a few frames");
    let names: Vec<_> = t.stages.iter().map(|s| s.key.stage).collect();
    assert_eq!(names, ["first", "second"], "in the order the walk ran them");
    for s in &t.stages {
        let ns = s.nanos.as_ref().unwrap_or_else(|e| panic!("{}: {e}", s.key.stage));
        assert!(*ns > 0, "{} has a nonzero time", s.key.stage);
    }
    assert!(t.late <= RING as u64 + 1, "read a few frames late: {}", t.late);
    assert_eq!(renderer.gpu_timing_skipped(), 0);
}
