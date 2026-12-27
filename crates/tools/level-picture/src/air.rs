//! The fog and the mist of a map's sky document over its picture
//! (docs/apps/studio/design/fog.md, "In the picture"): one pass over all
//! that was drawn, by its depth.
//!
//! ```text
//!  Veils ─┬─ airs ── those the eye is in, as sums ─┐
//!         └─ mists ─ the furthest first, plans ────┴─> mist.wgsl
//! ```
//!
//! `mist.wgsl` does for a pixel what `sky_edit::Veils::between` does for a
//! place; the test draws both.

use std::sync::{Arc, Mutex, PoisonError};

use frame_types::{RenderCamera, Slot};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use level_frame::{Attached, SceneLayer};
use native_render::Stage;
use native_render::program::ViewInputs;
use native_render::stage::StageWork;
use sky_edit::Veils;
use sky_edit::mist::{GRAIN, MAX_MISTS, Plan, SIDE, grain};

use crate::dress::{bytes, kept, rays};

/// The fogs one eye is in that are drawn: the first of them, which lead.
const PARTS: usize = 4;
/// Heights a fog's colours are read at.
const HEIGHTS: usize = 16;
const PART: usize = 20 + 4 * HEIGHTS;
const MIST: usize = 24;
/// Floats the shader's view has.
const UNIFORM: usize = 20 + PARTS * PART + MAX_MISTS * MIST;

/// What one frame's pass is given: `mist.wgsl`'s `View`.
fn uniform(veils: &Veils, seconds: f32, camera: &RenderCamera) -> Vec<f32> {
    let eye = camera.position;
    let parts = veils.air(eye).parts([0.0; 3]);
    let parts = &parts[..parts.len().min(PARTS)];
    let mut out = Vec::with_capacity(UNIFORM);
    let mut row = |[x, y, z]: [f32; 3], w: f32| out.extend([x, y, z, w]);
    row(eye, camera.far);
    for way in rays(camera) {
        row(way, 0.0);
    }
    let mists = veils.mists.len().min(MAX_MISTS);
    let is = |v: bool| f32::from(u8::from(v));
    row([parts.len() as f32, mists as f32, is(veils.by_depth)], is(veils.air_is_drawn));
    for (share, air) in parts {
        let (near, beyond) = (air.near, air.beyond.unwrap_or(sky_edit::Ramp { thickest: 0.0, ..air.near }));
        row(near.colour, near.thickest);
        row(beyond.colour, beyond.thickest);
        row([near.starts, near.full, beyond.starts], beyond.full);
        let low = air.low.map_or([0.0, 1.0, 0.0], |l| [l.base, l.fall, 1.0]);
        row(low, *share);
        let heights = air.by_height::<HEIGHTS>();
        let ([lo, hi], colours) = heights.unwrap_or_default();
        row([lo, hi, is(air.heights.is_some())], 0.0);
        for [r, g, b, by] in colours {
            row([r, g, b], by);
        }
    }
    out.resize(20 + PARTS * PART, 0.0);
    for i in veils.order(eye).into_iter().take(mists) {
        let m = &veils.mists[i];
        let [r, g, b] = m.colour;
        out.extend([m.at[0], m.at[1], m.size[0], m.size[1]]);
        out.extend([m.turn[0], m.turn[1], m.floor, m.ceiling]);
        out.extend([m.thick, m.most, m.top, m.torn]);
        out.extend([r, g, b, i as f32]);
        out.extend([m.repeats[0], m.repeats[1], m.begins[2], 0.0]);
        out.extend(m.begun(seconds));
    }
    out.resize(UNIFORM, 0.0);
    out
}

/// What the pass is drawn with, made once.
struct Gpu {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    depth: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    plans: wgpu::Texture,
    /// The plan each layer of `plans` holds.
    laid: Vec<Option<Plan>>,
    format: wgpu::TextureFormat,
}

/// A texture of one byte a texel, whole or empty.
fn table(
    device: &wgpu::Device,
    label: &str,
    side: usize,
    deep: usize,
    dimension: wgpu::TextureDimension,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: side as u32, height: side as u32, depth_or_array_layers: deep as u32 },
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Writes `deep` slices of `side` rows of as many bytes from slice `at`.
fn put(queue: &wgpu::Queue, texture: &wgpu::Texture, at: usize, side: usize, deep: usize, bytes: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x: 0, y: 0, z: at as u32 },
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side as u32), rows_per_image: Some(side as u32) },
        wgpu::Extent3d { width: side as u32, height: side as u32, depth_or_array_layers: deep as u32 },
    );
}

impl Gpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Gpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("air and mist"),
            source: wgpu::ShaderSource::Wgsl(include_str!("mist.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty,
            count: None,
        };
        let texture = |sample_type, view_dimension| wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        };
        let smooth = wgpu::TextureSampleType::Float { filterable: true };
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("air and mist"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, texture(smooth, wgpu::TextureViewDimension::D2Array)),
                entry(2, sampler),
                entry(3, texture(smooth, wgpu::TextureViewDimension::D3)),
                entry(4, sampler),
            ],
        });
        let depth = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("air and mist depth"),
            entries: &[entry(0, texture(wgpu::TextureSampleType::Depth, wgpu::TextureViewDimension::D2))],
        });
        let bound = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("air and mist"),
            bind_group_layouts: &[Some(&layout), Some(&depth)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("air and mist"),
            layout: Some(&bound),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            // It reads the depth, so it has none of its own.
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_air"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    // The picture's alpha is the frame's own.
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("air and mist"),
            size: (UNIFORM * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let plans = table(device, "mist plans", SIDE, MAX_MISTS, wgpu::TextureDimension::D2);
        let noise = table(device, "mist noise", GRAIN, GRAIN, wgpu::TextureDimension::D3);
        put(queue, &noise, 0, GRAIN, GRAIN, grain());
        let sampler = |address: wgpu::AddressMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("mist"),
                address_mode_u: address,
                address_mode_v: address,
                address_mode_w: address,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        let (held, around) = (sampler(wgpu::AddressMode::ClampToEdge), sampler(wgpu::AddressMode::Repeat));
        let from_above = plans.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let noise = noise.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("air and mist"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&from_above) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&held) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&noise) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&around) },
            ],
        });
        Gpu { pipeline, group, depth, uniform, plans, laid: vec![None; MAX_MISTS], format }
    }

    fn draw(&mut self, on: &On, encoder: &mut wgpu::CommandEncoder, frame: &Frame) {
        for (i, mist) in frame.veils.mists.iter().take(MAX_MISTS).enumerate() {
            if self.laid[i].as_ref() != Some(&mist.plan) {
                put(&on.queue, &self.plans, i, SIDE, 1, mist.plan.bytes());
                self.laid[i] = Some(mist.plan.clone());
            }
        }
        // One view a frame draws this, so the queue's write is this frame's.
        let floats = uniform(&frame.veils, frame.seconds, &frame.camera);
        on.queue.write_buffer(&self.uniform, 0, &bytes(&floats));
        let depth = on.depth.texture().create_view(&wgpu::TextureViewDescriptor {
            label: Some("air and mist depth"),
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        let scene = on.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("air and mist depth"),
            layout: &self.depth,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&depth) }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("air and mist"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &on.color,
                depth_slice: None,
                resolve_target: None,
                ops: kept(),
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_bind_group(1, &scene, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// What the frame's targets are, held by the pass's commands.
struct On {
    device: wgpu::Device,
    queue: wgpu::Queue,
    color: wgpu::TextureView,
    format: wgpu::TextureFormat,
    depth: wgpu::TextureView,
}

/// What one frame draws.
#[derive(Clone)]
struct Frame {
    veils: Arc<Veils>,
    seconds: f32,
    camera: RenderCamera,
}

/// [`Veils`] as a layer of the frame's scene, the last of them: it lies over
/// the sky's model and the objects too. Its GPU side is made at its first
/// draw and kept.
#[derive(Default)]
pub struct AirLayer {
    veils: Arc<Veils>,
    seconds: f32,
    gpu: Arc<Mutex<Option<Gpu>>>,
}

impl AirLayer {
    /// Draws `veils` from here on, so many seconds into their drift.
    pub fn wear(&mut self, veils: &Arc<Veils>, seconds: f32) {
        (self.veils, self.seconds) = (Arc::clone(veils), seconds);
    }

    fn frame(&self, camera: &RenderCamera) -> Option<Frame> {
        let veils = Some(Arc::clone(&self.veils)).filter(|v| !v.is_empty())?;
        Some(Frame { veils, seconds: self.seconds, camera: *camera })
    }

    /// Draws it on `on` over what is there, for a host with no frame of its
    /// own. Returns how many draws it made.
    pub fn lay(&self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera) -> usize {
        let Some(frame) = self.frame(camera) else { return 0 };
        let on = On {
            device: on.device.clone(),
            queue: on.queue.clone(),
            color: on.color.clone(),
            format: on.color_format,
            depth: on.depth.clone(),
        };
        lay(&self.gpu, &on, encoder, &frame);
        1
    }
}

/// Draws `frame` with what `gpu` keeps, made when it is not there.
fn lay(gpu: &Mutex<Option<Gpu>>, on: &On, encoder: &mut wgpu::CommandEncoder, frame: &Frame) {
    let mut gpu = gpu.lock().unwrap_or_else(PoisonError::into_inner);
    if gpu.as_ref().is_some_and(|g| g.format != on.format) {
        *gpu = None;
    }
    gpu.get_or_insert_with(|| Gpu::new(&on.device, &on.queue, on.format)).draw(on, encoder, frame);
}

impl SceneLayer for AirLayer {
    fn name(&self) -> &'static str {
        "the map's own air and mist"
    }

    fn build(&mut self, _: &mut frame_scene::SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)> {
        let Some(frame) = self.frame(camera) else { return Vec::new() };
        vec![(Slot::AfterLights, Box::new(Pass { frame, gpu: Arc::clone(&self.gpu) }))]
    }
}

struct Pass {
    frame: Frame,
    gpu: Arc<Mutex<Option<Gpu>>>,
}

impl Stage for Pass {
    fn name(&self) -> &'static str {
        "the map's own air and mist"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Fog)
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let (frame, gpu) = (self.frame.clone(), Arc::clone(&self.gpu));
        let on = On {
            device: t.device.clone(),
            queue: t.queue.clone(),
            color: t.color.clone(),
            format: t.color_format,
            depth: t.depth.clone(),
        };
        StageWork::Encoded(ExternalEncoded {
            ranges: 1,
            draws: 1,
            passes: 1,
            commands: Box::new(move |encoder| lay(&gpu, &on, encoder, &frame)),
        })
    }
}

#[cfg(test)]
#[path = "air_tests.rs"]
mod tests;
