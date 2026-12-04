//! The stereo draw's multiview run (docs/rewrites/native-render/stereo-single-pass.md,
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

use std::ops::Range;

use super::*;
use crate::stereo::single_pass::{EyeViews, Layered, write_eyes};

/// The two-layer targets a multiview run's stages draw on: their `D2Array`
/// views, both eyes at once.
pub(super) struct Attachments {
    pub colour: Target,
    pub depth: Target,
}

impl Attachments {
    fn of(colour: &Layered, depth: &Layered) -> Self {
        let whole = |l: &Layered| Target { texture: l.texture.clone(), view: l.array.clone(), format: l.format, size: l.size, level: 0 };
        Self { colour: whole(colour), depth: whole(depth) }
    }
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

/// The ops of `frame` drawn once for both eyes: the first stage of game
/// view `view` on the scene's targets that can be ([`Stage::stereo`] on
/// the scene's formats), and every such stage after it up to the first op
/// that is not one (a bind of the scene's targets continues the run).
/// `None` when no stage can.
pub(super) fn run(frame: &mut Frame, view: u8, device: &wgpu::Device, options: &RenderOptions) -> Option<Range<usize>> {
    let formats = (targets::COLOUR_FORMAT, targets::DEPTH_FORMAT);
    // The world stage that writes the Dynamic sun's block for both eyes
    // says so as it joins ([`Stage::stereo`]); the stages after it read it.
    crate::stereo::single_pass::set_sun_block_stereo(false);
    let mut bound = FRAME_TARGETS;
    let mut start = None;
    for (i, op) in frame.ops.iter_mut().enumerate() {
        let joins = match op {
            FrameOp::Bind { colour, depth } => {
                bound = (*colour, *depth);
                bound == FRAME_TARGETS
            }
            FrameOp::Stage { slot, stage } => {
                slot.view == view
                    && slot.slot.in_game_view()
                    && bound == FRAME_TARGETS
                    && stage.lighting_only().is_none()
                    && stage.cones().is_none()
                    && stage.stereo(device, formats, options.lighting)
            }
            _ => false,
        };
        match (start, joins) {
            (None, true) if matches!(op, FrameOp::Stage { .. }) => start = Some(i),
            (Some(s), false) => return Some(s..i),
            _ => {}
        }
    }
    start.map(|s| s..frame.ops.len())
}

/// `frame` drawn for both eyes with the ops `run` ([`run`]) recorded once:
/// what `frame_graph::walk_eyes`'s per-eye loop draws, with the run's
/// stages on the two-layer targets. Returns the right eye's report, which
/// counts the run.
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
    run: Range<usize>,
) -> (FrameReport, Option<gfx::timing::ActiveFrame>) {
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
    // the edge pass) are each eye's: the run ends at the first op one
    // follows.
    let end = (run.start..run.end - 1)
        .find(|&i| first.follows(i) || second.follows(i))
        .map_or(run.end, |i| i + 1);
    let run = run.start..end;
    // Nothing drawn before the run: the layers start from the frame's
    // clear, as the eyes' targets did.
    let fresh = frame.ops[..run.start].iter().all(|op| matches!(op, FrameOp::Bind { .. } | FrameOp::Cone(_)));
    let clear = Clear { color: frame.scene.clear_colour.or(FRAME_CLEAR.color), ..FRAME_CLEAR };
    let FrameOp::Stage { slot, .. } = &frame.ops[run.start] else { unreachable!("a run starts at a stage") };
    let slot = *slot;
    let eye_views = EyeViews::of([
        &view_inputs(&drawn.cameras[0], slot, size),
        &view_inputs(&drawn.cameras[1], slot, size),
    ]);

    drawn.enter(0);
    first.ops(frame, &drawn.cameras[0], 0..run.start);
    first.walk.submit();
    drawn.enter(1);
    second.ops(frame, &drawn.cameras[1], 0..run.start);
    write_eyes(gpu.device, gpu.queue, &eye_views);
    // The sun's block takes the right eye's rows from here.
    crate::stereo::single_pass::set_second_eye(Some(view_inputs(&drawn.cameras[1], slot, size)));
    second.stereo(frame, &drawn.cameras[0], run.clone(), &layers, &targets, fresh.then_some(clear));
    // The left eye's rest reads what the run left in its targets.
    second.walk.submit();
    crate::stereo::single_pass::set_second_eye(None);

    let len = frame.ops.len();
    let last = run.end - 1;
    drawn.enter(0);
    first.after_op(frame, &drawn.cameras[0], last);
    first.ops(frame, &drawn.cameras[0], run.end..len);
    first.finish(frame);
    if let Some((ring, zoomed)) = &drawn.scopes[0] {
        crate::immersive::set_walk_camera(Some(ring.camera(&drawn.pair[0])));
        draw_scope(gpu, left, scope, frame, zoomed, options, ring, contact_pipes);
    }
    // The stages that walk the right eye read the sun's block with that
    // eye's rows first: written after the left eye's submits, before the
    // right's.
    crate::stereo::single_pass::write_right_sun(gpu.queue);
    drawn.enter(1);
    second.after_op(frame, &drawn.cameras[1], last);
    second.ops(frame, &drawn.cameras[1], run.end..len);
    let report = second.finish(frame);
    if let Some((ring, zoomed)) = &drawn.scopes[1] {
        crate::immersive::set_walk_camera(Some(ring.camera(&drawn.pair[1])));
        draw_scope(gpu, right, scope, frame, zoomed, options, ring, contact_pipes);
    }
    report
}

impl Stepped<'_, '_> {
    /// What the graph draws after op `i` alone ([`Stepped::after`]).
    fn after_op(&mut self, frame: &mut Frame, cameras: &Cameras, i: usize) {
        let _drawing = crate::stage::Drawing::enter(frame);
        let view = |slot: SlotAt, size: (u32, u32)| view_inputs(cameras, slot, size);
        self.after(i, &frame.ops, cameras, &view);
    }

    /// The run's ops `run` on the two-layer `layers`, each stage's
    /// [`Stage::record_stereo`] with the left eye's inputs (`cameras`): the
    /// layers first take each eye's scene targets (`eyes`), or `clear`, and
    /// are copied back into them after.
    fn stereo(
        &mut self,
        frame: &mut Frame,
        cameras: &Cameras,
        run: Range<usize>,
        layers: &(Layered, Layered),
        eyes: &[(Target, Target); 2],
        clear: Option<Clear>,
    ) {
        let (colour, depth) = layers;
        match clear {
            Some(clear) => clear_layers(&mut self.walk.encoder, colour, depth, clear),
            None => copy(&mut self.walk.encoder, eyes, layers, true),
        }
        self.walk.stereo = Some(Attachments::of(colour, depth));
        {
            let _drawing = crate::stage::Drawing::enter(frame);
            let Frame { scene, ops, .. } = frame;
            let view = |slot: SlotAt, size: (u32, u32)| view_inputs(cameras, slot, size);
            for i in run {
                if let FrameOp::Stage { stage, .. } = &mut ops[i] {
                    stage.set_model_rows(&scene.rows);
                    stage.set_aux_depth(cameras.aux_swaps());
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
