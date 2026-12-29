//! `gfx::timing` through the frame graph (docs/extensions/agent/agent-api-render.md,
//! "GPU time per stage"): per-stage and per-pass GPU times of an armed
//! renderer, read a few frames late, with only pass-boundary timestamps.

use frame_types::{Slot, SlotAt, TargetRef};
use gfx::GfxContext;
use gfx::external::{ExternalAttachments, ExternalEncoded};
use gfx::timing::{RING, Source, StageTimes, Support, Timing};
use native_render::program::ViewInputs;
use native_render::{FrameOp, Renderer, Stage, StageWork};

use super::frame_graph::{clear, frame};

const SPIN: &str = "
@group(0) @binding(0) var<storage, read_write> out: array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var x = id.x;
    for (var i = 0u; i < 2048u; i++) { x = x * 1664525u + 1013904223u; }
    out[id.x] = x;
}";

/// A stage that encodes its own commands, as the post, water and HUD
/// stages do: one compute pass that spins long enough to be above the
/// timestamp's resolution. Its pass asks for stamps like every stage pass.
struct Spin {
    name: &'static str,
}

impl Stage for Spin {
    fn name(&self) -> &'static str {
        self.name
    }
    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let groups = 1024u32;
        let buffer = t.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("timing spin"),
            size: u64::from(groups) * 64 * 4,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let module = t.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("timing spin"),
            source: wgpu::ShaderSource::Wgsl(SPIN.into()),
        });
        let pipeline = t.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("timing spin"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let group = t.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
        });
        StageWork::Encoded(ExternalEncoded {
            ranges: 0,
            draws: 1,
            passes: 1,
            commands: Box::new(move |encoder| {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("spin"),
                    timestamp_writes: gfx::timing::pass_stamps("spin").compute(),
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(groups, 1, 1);
            }),
        })
    }
}

/// A stage whose commands begin a pass that takes no stamps: it says so.
struct Unstamped;

impl Stage for Unstamped {
    fn name(&self) -> &'static str {
        "unstamped"
    }
    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let colour = t.color.clone();
        StageWork::Encoded(ExternalEncoded {
            ranges: 0,
            draws: 0,
            passes: 1,
            commands: Box::new(move |encoder| {
                let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("unstamped"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &colour,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                });
            }),
        })
    }
}

fn two_stages() -> native_render::Frame {
    let at = SlotAt { slot: Slot::Outside, view: 0 };
    frame(vec![
        FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
        clear([0.0, 0.0, 0.0, 1.0]),
        FrameOp::Stage { slot: at, stage: Box::new(Spin { name: "first" }) },
        FrameOp::Stage { slot: at, stage: Box::new(Unstamped) },
        FrameOp::Stage { slot: at, stage: Box::new(Spin { name: "second" }) },
    ])
}

/// Draws until a timed frame is read back; the device is drained between
/// draws so the readback maps complete.
fn timed(renderer: &mut Renderer, device: &wgpu::Device) -> StageTimes {
    for _ in 0..(RING + 4) {
        renderer.draw(&mut two_stages(), None);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        if let Timing::Measured(t) = renderer.gpu_timing() {
            return t;
        }
    }
    panic!("a timed frame is read back within a few frames");
}

/// Unarmed, a renderer takes no timestamps. Armed, two stages that encode
/// their own passes get nonzero times in the order the walk ran them, with
/// pass-boundary timestamps alone (`TIMESTAMP_QUERY`, all Apple silicon
/// has): each pass takes its stamps from the stage's scope. A pass with no
/// stamps is named, never a zero; the frame's clear is timed in slot
/// `frame`; the frame's span holds every stage.
#[test]
fn encoded_stages_get_ordered_nonzero_times_from_their_passes() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let device = ctx.device.clone();
    let support = Support::from_features(device.features());
    let mut renderer = Renderer::new(ctx, (64, 48));
    if !gfx::timing::armed() {
        renderer.draw(&mut two_stages(), None);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let t = renderer.gpu_timing();
        assert!(matches!(t, Timing::Unarmed | Timing::NoTimestamps(_)), "unarmed takes none: {t:?}");
    }
    gfx::timing::arm();
    if !support.in_passes_bounds {
        renderer.draw(&mut two_stages(), None);
        match renderer.gpu_timing() {
            Timing::NoTimestamps(why) => assert!(why.contains("TIMESTAMP_QUERY"), "{why}"),
            other => panic!("no timestamps: {other:?}"),
        }
        return;
    }
    let t = timed(&mut renderer, &device);
    assert_eq!(t.source, Source::Display);
    let names: Vec<_> = t.stages.iter().map(|s| (s.key.slot, s.key.stage)).collect();
    assert_eq!(
        names,
        [("frame", "clear"), ("frame", "clear"), ("outside", "first"), ("outside", "unstamped"), ("outside", "second")],
        "the frame's opening clear, the guest's, then the stages in the order the walk ran them"
    );
    // A clear is a pass with no draws: Metal samples a render pass at its
    // vertex and fragment stages' boundaries, and it runs neither, so it is
    // timed where the adapter writes them and named where it does not.
    for clear in &t.stages[..2] {
        match &clear.nanos {
            Ok(_) => assert_eq!(clear.passes.len(), 1),
            Err(why) => assert!(why.contains("no timestamps"), "{why}"),
        }
    }
    let stage = |name| t.stages.iter().find(|s| s.key.stage == name).unwrap();
    let (first, second) = (stage("first"), stage("second"));
    for s in [first, second] {
        let ns = s.nanos.as_ref().unwrap_or_else(|e| panic!("{}: {e}", s.key.stage));
        assert!(*ns > 0, "{} has a nonzero time", s.key.stage);
        assert_eq!(s.passes.len(), 1);
        assert_eq!(s.passes[0].label, "spin");
    }
    // The walk's order is the list's (above), not the GPU's start times:
    // the two spins share no buffer, so the GPU may start the second
    // first. Both run inside the frame's span.
    let span_start = t.stages.iter().filter_map(|s| s.start_ns).min().unwrap();
    assert!(first.start_ns.unwrap() >= span_start && second.start_ns.unwrap() >= span_start);
    // Its pass asks for no stamps: it is timed where the adapter can write one
    // between commands, and named where it can not.
    match &stage("unstamped").nanos {
        Ok(_) => assert!(support.in_encoders, "timed by nothing"),
        Err(why) => assert!(why.contains("pass_stamps"), "{why}"),
    }
    let span = t.span_ns.expect("a span");
    assert!(span >= second.start_ns.unwrap() + second.nanos.clone().unwrap(), "the span holds every stage");
    assert!(t.covered_nanos() <= span);
    // Own times never overlap, and together they fit in the span. The two
    // spins share no buffer, so the GPU may run them side by side: the first
    // adds its work, the second adds only what runs past the first's end,
    // which can be nothing.
    for s in [first, second] {
        let own = s.own_ns.expect("a timed stage has an own time");
        assert!(own <= *s.nanos.as_ref().unwrap(), "{}: own {own}", s.key.stage);
    }
    assert!(first.own_ns.unwrap() > 0, "the first spin adds its own work");
    // With no time there is no own time: an adapter that stamps between
    // commands times it, as above.
    let unstamped = stage("unstamped");
    assert_eq!(unstamped.own_ns.is_some(), unstamped.nanos.is_ok());
    assert!(t.own_nanos() <= span, "own {} span {span}", t.own_nanos());
    assert!(t.late <= RING as u64 + 1, "read a few frames late: {}", t.late);
    // The process's history has the frames too, for profile.gpu.
    let drained = gfx::timing::drain();
    assert!(drained.frames.iter().any(|f| f.stages.iter().any(|s| s.key.stage == "first")));
    assert!(gfx::timing::adapter().is_some_and(|a| a.support.in_passes_bounds));
}
