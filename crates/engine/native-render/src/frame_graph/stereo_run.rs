//! The stereo draw's multiview run (docs/engine/native-render/stereo-single-pass.md,
//! "The frame graph's run"): the stages of the first game view whose
//! per-eye inputs are all in the eye block (`Stage::stereo`) are recorded
//! once, in the right eye's walk, on a two-layer scene colour and depth
//! (`Targets::stereo_layers`), and drawn for both eyes by one multiview
//! pass each. Each eye's ops before and after the run are walked on the
//! eye's own targets as before; the run starts from the eyes' targets
//! (copied into the layers, or the frame's clear when nothing drew before
//! it) and leaves its layers copied back into them, so every stage after it
//! reads its eye's colour and depth where it always has.
//!
//! The order the GPU sees: the left eye's ops before the run (submitted),
//! the right eye's, the run (submitted), then the left eye's rest
//! (submitted) and the right eye's. Every stage still records and submits
//! the left eye before the right, so its queue writes stay in eye order.
//!
//! A frame has more than one run where stages that stay per eye sit
//! between stages that do not (the light passes come after the decals and
//! the layers the opaque block draws): each run copies the eyes' targets
//! in and out, so the ops between two runs are walked by each eye in turn
//! on its own targets before the next run starts.

use std::ops::Range;

use super::*;
use crate::stereo::single_pass::{EyeViews, Layered, write_eyes};

/// The two-layer targets a multiview run's stages draw on: their `D2Array`
/// views, both eyes at once.
pub(super) struct Attachments {
    pub colour: Target,
    pub depth: Target,
    /// The targets the run's stages peek, each as the two-layer copy of
    /// both eyes' ([`peek_layers`]).
    pub peeks: Vec<(TargetRef, Layered)>,
}

impl Attachments {
    fn of(colour: &Layered, depth: &Layered, peeks: Vec<(TargetRef, Layered)>) -> Self {
        let whole = |l: &Layered| Target {
            texture: l.texture.clone(),
            view: l.array.clone(),
            layers: l.array.clone(),
            format: l.format,
            size: l.size,
            level: 0,
        };
        Self { colour: whole(colour), depth: whole(depth), peeks }
    }
}

/// The two-layer copies of the targets the stages of `run` peek
/// ([`Stage::samples`]), each eye's target copied into its layer: the
/// layered peek a stage's program reads at the eye's layer
/// (`shaders::psh::PixelOptions::layered`). Encoded on `right`'s walk, after
/// both eyes' ops before the run; the left eye's were submitted. A target
/// the eyes hold at different sizes or formats, or one that is not made, is
/// left out: its stage then finds the right eye's own.
fn peek_layers(left: &mut Walk<'_, '_>, right: &mut Walk<'_, '_>, frame: &Frame, run: &Range<usize>) -> Vec<(TargetRef, Layered)> {
    let mut refs: Vec<TargetRef> = Vec::new();
    for op in &frame.ops[run.clone()] {
        let FrameOp::Stage { stage, .. } = op else { continue };
        for r in stage.samples() {
            if !matches!(r, TargetRef::None | TargetRef::SceneColour | TargetRef::SceneDepth) && !refs.contains(&r) {
                refs.push(r);
            }
        }
    }
    let mut peeks = Vec::new();
    for r in refs {
        let (Some(l), Some(rt)) = (left.target(r), right.target(r)) else { continue };
        if l.size != rt.size || l.format != rt.format {
            continue;
        }
        let layered = left.targets.stereo_peek(left.gpu.device, r, l.size, l.format);
        let extent = wgpu::Extent3d { width: l.size.0, height: l.size.1, depth_or_array_layers: 1 };
        for (n, target) in [&l, &rt].into_iter().enumerate() {
            right.encoder.copy_texture_to_texture(target.image_copy(), layered.layer_copy(n as u32), extent);
        }
        peeks.push((r, layered));
    }
    peeks
}

/// What a two-eye draw walks each eye with: the eye's camera table and
/// camera, and its scope ring's zoomed table where a sight is raised.
pub(super) struct Eyes {
    pub cameras: [Cameras; 2],
    pub pair: [RenderCamera; 2],
    pub scopes: [Option<(crate::immersive::Scope, Cameras)>; 2],
    /// The draw is the headset's: each eye's walk is named to the HUD and
    /// the scope ([`crate::immersive::set_eye`]).
    pub immersive: bool,
}

impl Eyes {
    /// Eye `n`'s walk is the one in progress.
    fn enter(&self, n: usize) {
        crate::immersive::set_eye(self.immersive.then_some(n));
        crate::pass_tree::set_eye(Some(n));
        crate::immersive::set_walk_camera(Some(self.pair[n]));
    }
}

/// The fewest stages a run after the first has: each run copies both
/// eyes' scene colour and depth into the layers and back, which a run of a
/// few light passes over small scissors does not earn back.
const MIN_LATER_RUN: usize = 3;

/// The runs of `frame` drawn once for both eyes, in order: the stages of
/// game view `view` on the scene's targets that can be ([`Stage::stereo`]
/// on the scene's formats), each run a stage that can and every such stage
/// after it up to the first op that is not one (a bind of the scene's
/// targets continues it; a stage this walk does not draw, for another
/// lighting or cone setting, is passed over). Empty when no stage can.
pub(super) fn run(frame: &mut Frame, view: u8, device: &wgpu::Device, options: &RenderOptions) -> Vec<Range<usize>> {
    let formats = (targets::COLOUR_FORMAT, targets::DEPTH_FORMAT);
    let sharp = matches!(options.shadows, crate::options::Shadows::High | crate::options::Shadows::Ultra);
    // The world stage that writes the Dynamic sun's block for both eyes
    // says so as it joins ([`Stage::stereo`]); the stages after it read it.
    crate::stereo::single_pass::set_sun_block_stereo(false);
    enum Op {
        Joins,
        Passed,
        Ends,
    }
    let mut bound = FRAME_TARGETS;
    let mut runs: Vec<(usize, Range<usize>)> = Vec::new();
    let mut start: Option<(usize, usize)> = None;
    for (i, op) in frame.ops.iter_mut().enumerate() {
        let state = match op {
            FrameOp::Bind { colour, depth } => {
                bound = (*colour, *depth);
                if bound == FRAME_TARGETS { Op::Joins } else { Op::Ends }
            }
            FrameOp::Stage { slot, stage } => {
                let skipped = stage.lighting_only().is_some_and(|m| m != options.lighting)
                    || crate::glow_lights::skips(stage.glow_light(), options.lighting)
                    || crate::glow_lights::skips_replaced(stage.evolved_replaced(), options.lighting)
                    || stage.cones().is_some_and(|c| (c == Cones::Shadowed) != options.cones_shadowed());
                if skipped {
                    Op::Passed
                } else if slot.view == view
                    && slot.slot.in_game_view()
                    && bound == FRAME_TARGETS
                    && stage.cones().is_none()
                    && stage.stereo(device, formats, options.lighting, sharp)
                {
                    Op::Joins
                } else {
                    Op::Ends
                }
            }
            // A cone's bookkeeping, and the cone shadows' ops in a frame
            // that does not shadow cones (the walk skips them), touch no
            // target: the run carries on across them, which keeps the
            // light passes and the stages after them in one run, one
            // copy in and out for the lot.
            FrameOp::Cone(_) => Op::Passed,
            FrameOp::OnCones(_) if !options.cones_shadowed() => Op::Passed,
            _ => Op::Ends,
        };
        let is_stage = matches!(op, FrameOp::Stage { .. });
        match state {
            Op::Joins if is_stage => match &mut start {
                Some((_, stages)) => *stages += 1,
                None => start = Some((i, 1)),
            },
            Op::Ends => {
                if let Some((s, stages)) = start.take() {
                    runs.push((stages, s..i));
                }
            }
            _ => {}
        }
    }
    if let Some((s, stages)) = start {
        runs.push((stages, s..frame.ops.len()));
    }
    runs.into_iter()
        .enumerate()
        .filter(|(n, (stages, _))| *n == 0 || *stages >= MIN_LATER_RUN)
        .map(|(_, (_, range))| range)
        .collect()
}

/// `frame` drawn for both eyes with the ops of each of `runs` ([`run`])
/// recorded once: what `frame_graph::walk_eyes`'s per-eye loop draws, with
/// the runs' stages on the two-layer targets. Returns the right eye's
/// report, which counts the runs.
#[allow(clippy::too_many_arguments)]
pub(super) fn walk(
    gpu: &Gpu<'_>,
    eyes: &mut [Targets; 2],
    scope: &mut ScopeGear<'_>,
    frame: &mut Frame,
    drawn: &Eyes,
    options: RenderOptions,
    source: gfx::timing::Source,
    contact_pipes: Option<&std::sync::Arc<crate::contact_ao::Pipes>>,
    runs: Vec<Range<usize>>,
) -> (FrameReport, Option<gfx::timing::ActiveFrame>) {
    use crate::stereo::single_pass::{set_second_eye, stash_sun, write_both_sun, write_right_sun};
    let [left, right] = eyes;
    let layers = left.stereo_layers(gpu.device);
    let scene = |t: &mut Targets| {
        let colour = t.get(gpu.device, TargetRef::SceneColour).expect("scene colour");
        let depth = t.get(gpu.device, TargetRef::SceneDepth).expect("scene depth");
        (colour, depth)
    };
    let targets = [scene(&mut *left), scene(&mut *right)];
    let size = targets[0].0.size;
    drawn.enter(0);
    let mut first = Stepped::begin(gpu, &mut *left, frame, &drawn.cameras[0], options, gfx::timing::Source::Private, contact_pipes, false);
    drawn.enter(1);
    let mut second = Stepped::begin(gpu, &mut *right, frame, &drawn.cameras[1], options, source, contact_pipes, true);
    // The graph's own stages (the contact shadows, the reflections' copy,
    // the edge pass) are each eye's: a run ends at the first op one
    // follows.
    let runs: Vec<Range<usize>> = runs
        .into_iter()
        .map(|run| {
            let end = (run.start..run.end - 1)
                .find(|&i| first.follows(i) || second.follows(i))
                .map_or(run.end, |i| i + 1);
            run.start..end
        })
        .collect();
    // Nothing drawn before the first run: its layers start from the
    // frame's clear, as the eyes' targets did.
    let fresh = frame.ops[..runs[0].start].iter().all(|op| matches!(op, FrameOp::Bind { .. } | FrameOp::Cone(_)));
    let clear = Clear { color: frame.scene.clear_colour.or(FRAME_CLEAR.color), ..FRAME_CLEAR };

    // The ops before `at` are walked by both eyes.
    let mut at = 0;
    for (n, run) in runs.iter().enumerate() {
        let FrameOp::Stage { slot, .. } = &frame.ops[run.start] else { unreachable!("a run starts at a stage") };
        let slot = *slot;
        let eye_views = EyeViews::of([
            &view_inputs(&drawn.cameras[0], slot, size),
            &view_inputs(&drawn.cameras[1], slot, size),
        ]);
        drawn.enter(0);
        if n > 0 {
            first.after_op(frame, &drawn.cameras[0], at - 1);
        }
        first.ops(frame, &drawn.cameras[0], at..run.start);
        first.walk.submit();
        drawn.enter(1);
        if n > 0 {
            // The ops between two runs walk the right eye with its rows
            // first in the sun's block; the run takes both back.
            write_right_sun(gpu.queue);
            second.after_op(frame, &drawn.cameras[1], at - 1);
        }
        second.ops(frame, &drawn.cameras[1], at..run.start);
        if n > 0 {
            second.walk.submit();
            write_both_sun(gpu.queue);
        }
        write_eyes(gpu.device, gpu.queue, &eye_views);
        // The sun's block takes the right eye's rows from here.
        set_second_eye(Some(view_inputs(&drawn.cameras[1], slot, size)));
        // What the run's stages peek, both eyes' picture of it: after the
        // ops before the run, which draw it.
        let peeks = peek_layers(&mut first.walk, &mut second.walk, frame, run);
        second.stereo(frame, &drawn.cameras[0], run.clone(), &layers, &targets, peeks, (n == 0 && fresh).then_some(clear));
        // The left eye's rest reads what the run left in its targets.
        second.walk.submit();
        set_second_eye(None);
        at = run.end;
    }

    let len = frame.ops.len();
    let last = at - 1;
    drawn.enter(0);
    first.after_op(frame, &drawn.cameras[0], last);
    first.ops(frame, &drawn.cameras[0], at..len);
    first.finish(frame);
    if let Some((ring, zoomed)) = &drawn.scopes[0] {
        crate::immersive::set_walk_camera(Some(ring.camera(&drawn.pair[0])));
        draw_scope(gpu, left, scope, frame, zoomed, options, ring, contact_pipes);
    }
    // The stages that walk the right eye read the sun's block with that
    // eye's rows first: written after the left eye's submits, before the
    // right's.
    write_right_sun(gpu.queue);
    drawn.enter(1);
    second.after_op(frame, &drawn.cameras[1], last);
    second.ops(frame, &drawn.cameras[1], at..len);
    let report = second.finish(frame);
    if let Some((ring, zoomed)) = &drawn.scopes[1] {
        crate::immersive::set_walk_camera(Some(ring.camera(&drawn.pair[1])));
        draw_scope(gpu, right, scope, frame, zoomed, options, ring, contact_pipes);
    }
    stash_sun(None);
    report
}

impl Stepped<'_, '_> {
    /// What the graph draws after op `i` alone ([`Stepped::after`]).
    fn after_op(&mut self, frame: &mut Frame, cameras: &Cameras, i: usize) {
        let _drawing = crate::stage::Drawing::enter(frame);
        let view = |slot: SlotAt, size: (u32, u32)| view_inputs(cameras, slot, size);
        self.after(i, &mut frame.ops, cameras, &view);
    }

    /// The run's ops `run` on the two-layer `layers`, each stage's
    /// [`Stage::record_stereo`] with the left eye's inputs (`cameras`): the
    /// layers first take each eye's scene targets (`eyes`), or `clear`, and
    /// are copied back into them after.
    #[allow(clippy::too_many_arguments)]
    fn stereo(
        &mut self,
        frame: &mut Frame,
        cameras: &Cameras,
        run: Range<usize>,
        layers: &(Layered, Layered),
        eyes: &[(Target, Target); 2],
        peeks: Vec<(TargetRef, Layered)>,
        clear: Option<Clear>,
    ) {
        let (colour, depth) = layers;
        match clear {
            Some(clear) => clear_layers(&mut self.walk.encoder, colour, depth, clear),
            None => copy(&mut self.walk.encoder, eyes, layers, true),
        }
        self.walk.stereo = Some(Attachments::of(colour, depth, peeks));
        {
            let _drawing = crate::stage::Drawing::enter(frame);
            let Frame { scene, ops, .. } = frame;
            let view = |slot: SlotAt, size: (u32, u32)| view_inputs(cameras, slot, size);
            for i in run {
                if let FrameOp::Stage { stage, .. } = &mut ops[i] {
                    stage.set_model_rows(&scene.rows);
                    stage.set_casters(&**scene, self.walk.options.shadows);
                    stage.set_aux_depth(cameras.aux_swaps());
                    stage.set_bounds(&**scene);
                }
                self.walk.op(&mut ops[i], &view);
            }
        }
        self.walk.stereo = None;
        copy(&mut self.walk.encoder, eyes, layers, false);
    }
}

/// Each eye's scene colour and depth copied into its layer (`into`), or
/// its layer copied back into them.
fn copy(encoder: &mut wgpu::CommandEncoder, eyes: &[(Target, Target); 2], (colour, depth): &(Layered, Layered), into: bool) {
    for (n, (c, d)) in eyes.iter().enumerate() {
        for (target, layered) in [(c, colour), (d, depth)] {
            let extent = wgpu::Extent3d { width: target.size.0, height: target.size.1, depth_or_array_layers: 1 };
            let layer = layered.layer_copy(n as u32);
            if into {
                encoder.copy_texture_to_texture(target.image_copy(), layer, extent);
            } else {
                encoder.copy_texture_to_texture(layer, target.image_copy(), extent);
            }
        }
    }
}

/// Both layers cleared as the frame's opening clear clears each eye's
/// targets.
fn clear_layers(encoder: &mut wgpu::CommandEncoder, colour: &Layered, depth: &Layered, clear: Clear) {
    let colour_load = clear.color.map_or(wgpu::LoadOp::Load, |[r, g, b, a]| {
        wgpu::LoadOp::Clear(wgpu::Color { r: r.into(), g: g.into(), b: b.into(), a: a.into() })
    });
    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("stereo layers clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &colour.array,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: colour_load, store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &depth.array,
            depth_ops: Some(wgpu::Operations {
                load: clear.depth.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: depth.format.has_stencil_aspect().then(|| wgpu::Operations {
                load: clear.stencil.map_or(wgpu::LoadOp::Load, |s| wgpu::LoadOp::Clear(u32::from(s))),
                store: wgpu::StoreOp::Store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: Some(crate::stereo::single_pass::MULTIVIEW_MASK),
    });
    drop(pass);
}
