//! The 3D sky's bodies' paint in the frame graph
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3b. The painted
//! art on the bodies"): before a game view's volumetrics stage, which draws
//! the bodies, each body's painted parts are drawn through their own
//! retail shaders from the view's eye into its paint
//! (`crate::sky_paint`): the sky's objects stage replayed under
//! [`crate::sky_paint::capture_scope`], the ring's into the six faces of its
//! cube (`probe::face_camera_of`), a sphere's into its layer through
//! [`crate::sky_paint::sphere_camera`], each view twice, over black and
//! over grey, which give the parts' colour and cover whatever their blend
//! ([`Resolve`]), then the levels by the probe's box filter. Once a plan (`sky_paint::Plan::key`) and again on a cut: the
//! parts do not change while the level runs.

use std::sync::Mutex;

use frame_scene::RenderCamera;
use frame_types::SlotAt;
use sky_light::sky3d::MAX_BODIES;

use crate::passes::Pass;
use crate::program::ViewInputs;
use crate::sky_paint::{self, RING_FACE, SPHERE_EDGE, Shot};
use crate::stage::FrameOp;

/// The grey the second capture is drawn over: with the first, over black,
/// it gives the parts' cover whatever their blend ([`Resolve`]), and its
/// half keeps a bright part's sum under 1.
const GREY: f32 = 0.5;

/// One view's capture targets: the parts over black and over [`GREY`], and
/// their depth, `size` texels a side.
struct Targets {
    black: super::Target,
    grey: super::Target,
    depth: super::Target,
    size: u32,
}

/// The pass that makes a body's paint from its two captures. The parts
/// draw onto what is there as `S + T dst` (their blend, whatever it is:
/// `sky_one_alpha_env`'s, an additive one, several passes in turn), so over
/// black the capture is `S` and over grey `S + GREY T`: the paint is `S`,
/// premultiplied, with `1 - T` (the mean over the channels) as its cover,
/// and the body drawn `paint.rgb + sky (1 - paint.a)` is the original sky's
/// pixel. The draw's own alpha is not read: what the sky writes there is
/// not what it blends by.
struct Resolve {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

const RESOLVE_WGSL: &str = r#"
@group(0) @binding(0) var black: texture_2d<f32>;
@group(0) @binding(1) var grey: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(dst);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let s = textureLoad(black, vec2i(id.xy), 0).rgb;
    let g = textureLoad(grey, vec2i(id.xy), 0).rgb;
    let t = clamp(dot(g - s, vec3f(1.0 / 3.0)) / GREY, 0.0, 1.0);
    textureStore(dst, vec2i(id.xy), vec4f(s, 1.0 - t));
}
"#;

impl Resolve {
    fn new(device: &wgpu::Device) -> Self {
        const _: () = assert!(matches!(super::targets::COLOUR_FORMAT, wgpu::TextureFormat::Rgba8Unorm), "RESOLVE_WGSL stores rgba8unorm");
        let read = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky paint resolve"),
            entries: &[
                read(0),
                read(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: super::targets::COLOUR_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let source = format!("const GREY: f32 = {GREY:?};\n{RESOLVE_WGSL}");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky paint resolve"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sky paint resolve"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("sky paint resolve"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline, layout }
    }

    /// Writes level 0 of `layer` of `dst` from `into`'s two captures.
    fn encode(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, into: &Targets, dst: &wgpu::Texture, layer: u32) {
        let level = dst.create_view(&wgpu::TextureViewDescriptor {
            label: Some("sky paint level 0"),
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_mip_level: 0,
            mip_level_count: Some(1),
            base_array_layer: layer,
            array_layer_count: Some(1),
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky paint resolve"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&into.black.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&into.grey.view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&level) },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("sky paint resolve"),
            timestamp_writes: gfx::timing::pass_stamps("sky paint resolve").compute(),
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        let n = into.size.div_ceil(8);
        pass.dispatch_workgroups(n, n, 1);
    }
}

/// Frames a plan whose bodies do not all draw (a part's pipeline not yet
/// made) is captured again before what drew is kept.
const TRIES: u32 = 30;

/// The plan being tried and its tries so far.
static TRYING: Mutex<(u64, u32)> = Mutex::new((0, 0));

impl super::Walk<'_, '_> {
    /// The parts the capture scope admits, drawn under the view `words`
    /// over black and over [`GREY`] on `into`, then resolved into level 0
    /// of layer `dst.1` of `dst.0` ([`Resolve`]).
    #[allow(clippy::too_many_arguments)]
    fn capture_view(
        &mut self,
        ops: &mut [FrameOp],
        view: u8,
        words: &[u32; 48],
        into: &Targets,
        dst: (&wgpu::Texture, u32),
        resolve: &Resolve,
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        self.replay_view(ops, view, words, into.size, (&into.black, &into.depth), [0.0; 4], false, inputs);
        self.replay_view(ops, view, words, into.size, (&into.grey, &into.depth), [GREY, GREY, GREY, 0.0], false, inputs);
        resolve.encode(self.gpu.device, &mut self.encoder, into, dst.0, dst.1);
    }

    /// The bodies' paint for game view `view` seen by `camera`, when it is
    /// due: under the 3D sky, for a plan not yet captured or on a `cut`. A
    /// frame whose view draws no sky leaves the paint as it is. A body
    /// whose part drew nothing is drawn plain and named.
    pub(super) fn body_paint(
        &mut self,
        ops: &mut [FrameOp],
        view: u8,
        camera: &RenderCamera,
        cut: bool,
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        // A multiview run draws its stages on the two eyes' targets: the
        // capture waits for a walk of one view.
        if !crate::day_cycle::sky_3d() || self.stereo.is_some() {
            return;
        }
        let plan = sky_paint::plan();
        if plan.key == 0 {
            return;
        }
        let device = self.gpu.device;
        let shared = crate::volumes_gpu::shared_for(device);
        if shared.lock().unwrap_or_else(|e| e.into_inner()).paint_captured() == plan.key && !cut {
            return;
        }
        let has_sky = ops.iter().any(|op| match op {
            FrameOp::Stage { slot, stage } => {
                slot.view == view && slot.slot.in_game_view() && stage.mirrors() && stage.pass() == Some(Pass::Sky)
            }
            _ => false,
        });
        if !has_sky {
            return;
        }
        let (ring, spheres) = shared.lock().unwrap_or_else(|e| e.into_inner()).paint_targets(device);
        let target = |size: u32| Targets {
            black: super::Target::new(device, "sky paint capture", (size, size), super::targets::COLOUR_FORMAT, 1),
            grey: super::Target::new(device, "sky paint capture over grey", (size, size), super::targets::COLOUR_FORMAT, 1),
            depth: super::Target::new(device, "sky paint capture depth", (size, size), super::targets::DEPTH_FORMAT, 1),
            size,
        };
        let resolve = Resolve::new(device);
        let mut shots = [None; MAX_BODIES];
        let mut layers = Vec::new();
        for (i, shot) in plan.shots.iter().enumerate() {
            let Some(shot) = *shot else { continue };
            let _capturing = sky_paint::capture_scope(i as u8);
            let before = self.report.draws;
            match shot {
                Shot::Ring { .. } => {
                    let into = target(RING_FACE);
                    for face in 0..6u8 {
                        let words = super::probe::face_words_of(&super::probe::face_camera_of(camera.position, face, camera, RING_FACE), RING_FACE);
                        self.capture_view(ops, view, &words, &into, (&ring, u32::from(face)), &resolve, inputs);
                    }
                }
                Shot::Sphere { part, layer } => {
                    let into = target(SPHERE_EDGE);
                    let words = super::probe::face_words_of(&sky_paint::sphere_camera(&part, camera), SPHERE_EDGE);
                    self.capture_view(ops, view, &words, &into, (&spheres, layer), &resolve, inputs);
                    layers.push(layer as u8);
                }
            }
            if self.report.draws > before {
                shots[i] = Some(shot);
            }
        }
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("sky paint mips") });
        let mips = super::probe::Mips::new(device);
        let mut dispatches = 0;
        if shots.iter().flatten().any(|s| matches!(s, Shot::Ring { .. })) {
            dispatches += mips.encode(device, &mut self.encoder, &ring, &[0, 1, 2, 3, 4, 5]);
        }
        dispatches += mips.encode(device, &mut self.encoder, &spheres, &layers);
        if let Some(scope) = scope {
            scope.close(None);
        }
        if dispatches > 0 {
            self.report.stages += 1;
        }
        // A plan whose bodies all drew is kept; one with a body that drew
        // nothing is tried again for [`TRIES`] frames, then kept as it is,
        // that body drawn plain.
        let whole = plan.shots.iter().zip(&shots).all(|(planned, drew)| planned.is_some() == drew.is_some());
        let settled = whole || {
            let mut trying = TRYING.lock().unwrap_or_else(|e| e.into_inner());
            if trying.0 != plan.key {
                *trying = (plan.key, 0);
            }
            trying.1 += 1;
            trying.1 >= TRIES
        };
        let sources = crate::sky_bodies::sources();
        if settled {
            for source in &plan.missing {
                logging::warn!(
                    target: "native_render",
                    "3D sky: the body from {source} has no paint (its part's picture did not load or read as its body); it draws as a plain lit body"
                );
            }
            for (i, _) in plan.shots.iter().zip(&shots).enumerate().filter(|(_, (p, d))| p.is_some() && d.is_none()) {
                let source = sources.get(i).and_then(|(_, s)| s.clone()).unwrap_or_default();
                logging::warn!(
                    target: "native_render",
                    "3D sky: the body from {source} has no paint (its parts drew nothing into it in {TRIES} frames); it draws as a plain lit body"
                );
            }
        }
        shared.lock().unwrap_or_else(|e| e.into_inner()).paint_drawn(if settled { plan.key } else { 0 }, shots);
    }
}
