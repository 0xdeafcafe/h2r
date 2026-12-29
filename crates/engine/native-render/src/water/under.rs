//! The underwater view (docs/engine/native-render/water.md, "Underwater"):
//! a game-neutral stage that fogs the whole frame when the eye is under a
//! water surface, and the values the water shader fogs its own surface
//! with when seen from below.
//!
//! - [`select`] chooses the fog setting of the volume the eye is in, when the
//!   view adapter reports the eye is under water.
//! - [`Pass`] is the full-screen stage, run after the water: every pixel
//!   becomes `fog + 0.5 T (scene - fog)`, `T = exp(-murkiness * distance)`
//!   ([`fogged`]), the distance from the eye to the point the depth holds
//!   ([`world_at`]).
//! - [`set_look`] writes the same fog into a look block, which the water
//!   shader's surface-from-below branch reads.
//!
//! The adapter gives the settings (a level's, from its pack); nothing here
//! names a game.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gfx::external::ExternalAttachments;
use level_packs::water_pack::Underwater;
use wgpu::util::DeviceExt as _;

use super::LOOK_FLOATS;
use crate::family::FRAME_FLOATS;

/// The shader (`under.wgsl`), after `family::VIEW`.
pub const WGSL: &str = include_str!("under.wgsl");

/// The weight retail puts on the scene (`c255.x`), read from both the
/// full-screen pass and the water shader.
pub const DARKEN: f32 = 0.5;

/// The row of the look block whose z holds the underwater flag (the
/// `curves` row).
const FLAG_ROW: usize = 17;
/// The row of the look block that holds the fog colour and murkiness.
const FOG_ROW: usize = 18;

/// The underwater setting in force: what the view fogs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Active {
    pub murkiness: f32,
    /// Linear, unexposed.
    pub fog: [f32; 3],
}

/// The setting that applies among a level's `settings` at `eye`: that of
/// the volume it is in, by the test the simulation makes
/// ([`sim_core::water::within`]). The first where no volume holds it, as in
/// a pack from before there were volumes.
pub fn select(settings: &[Underwater], eye: [f32; 3]) -> Option<Active> {
    let holds = |u: &&Underwater| u.volumes.iter().any(|v| sim_core::water::within(&v.planes, eye));
    let u = settings.iter().find(holds).or(settings.first())?;
    Some(Active { murkiness: u.murkiness, fog: u.fog_color })
}

/// Commands recorded into a frame's encoder.
type Commands = Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>;

/// The water's `surfaces`, then `fog` over them and all behind them: the
/// draws and the commands of both. The fog is drawn with no surface in view.
pub fn after(surfaces: Option<(usize, Commands)>, fog: Option<Commands>) -> Option<(usize, Commands)> {
    let Some(fog) = fog else { return surfaces };
    let Some((draws, draw)) = surfaces else { return Some((0, fog)) };
    let both = move |encoder: &mut wgpu::CommandEncoder| {
        draw(encoder);
        fog(encoder);
    };
    Some((draws, Box::new(both)))
}

/// The share of the scene that is left after `distance`: `exp(-murkiness *
/// distance)`.
pub fn transmittance(murkiness: f32, distance: f32) -> f32 {
    (-murkiness * distance).exp()
}

/// The colour of a point `distance` from the eye whose colour is `scene`:
/// `fog + 0.5 T (scene - fog)`. All three in one space (the stage's is the
/// screen's, the water's the exposed one).
pub fn fogged(scene: [f32; 3], fog: [f32; 3], murkiness: f32, distance: f32) -> [f32; 3] {
    let t = DARKEN * transmittance(murkiness, distance);
    std::array::from_fn(|i| fog[i] + t * (scene[i] - fog[i]))
}

/// Writes `active` into a look block ([`super::look_block`]): the flag the
/// water shader tests and the fog. `None` clears them (the eye above
/// water: the block is as it was).
pub fn set_look(block: &mut [f32; LOOK_FLOATS], active: Option<&Active>) {
    let (flag, fog) = match active {
        Some(a) => (1.0, [a.fog[0], a.fog[1], a.fog[2], a.murkiness]),
        None => (0.0, [0.0; 4]),
    };
    block[4 * FLAG_ROW + 2] = flag;
    block[4 * FOG_ROW..4 * FOG_ROW + 4].copy_from_slice(&fog);
}

/// The world point under window pixel `(x, y)` of a target `size` pixels
/// wide and high whose view depth is `w`: the inverse of the view
/// epilogue (`family/view.wgsl`, `h1_position`), from the frame block
/// `frame` (`family::frame_bytes`). What `under_world` computes.
pub fn world_at(frame: &[f32; FRAME_FLOATS], pixel: [f32; 2], size: [f32; 2], w: f32) -> [f32; 3] {
    let v = |k: usize| -> [f32; 4] { [frame[4 * k], frame[4 * k + 1], frame[4 * k + 2], frame[4 * k + 3]] };
    let (c0, c1, c3, c10, c11, viewport, clip) = (v(0), v(1), v(3), v(4), v(5), v(6), v(7));
    let n = [2.0 * pixel[0] / size[0] - 1.0, 1.0 - 2.0 * pixel[1] / size[1]];
    let window = [(n[0] + 1.0) * 0.5 * viewport[0] + viewport[3], (1.0 - n[1]) * 0.5 * viewport[1] + clip[3]];
    let q = [(window[0] - c11[0]) / c10[0], (window[1] - c11[1]) / c10[1]];
    let sub = |a: [f32; 4], k: f32, b: [f32; 4]| -> [f32; 3] { [a[0] - k * b[0], a[1] - k * b[1], a[2] - k * b[2]] };
    let (a0, a1, a2) = (sub(c0, q[0], c3), sub(c1, q[1], c3), [c3[0], c3[1], c3[2]]);
    let b = [-(c0[3] - q[0] * c3[3]), -(c1[3] - q[1] * c3[3]), w - c3[3]];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (x12, x20, x01) = (cross(a1, a2), cross(a2, a0), cross(a0, a1));
    let det = dot(a0, x12);
    std::array::from_fn(|i| (b[0] * x12[i] + b[1] * x20[i] + b[2] * x01[i]) / det)
}

struct Copies {
    size: wgpu::Extent3d,
    formats: (wgpu::TextureFormat, wgpu::TextureFormat),
    colour: wgpu::Texture,
    depth: wgpu::Texture,
    group: wgpu::BindGroup,
}

/// The full-screen stage's GPU side: its pipeline per colour format, the
/// scene copies it reads and its two small buffers.
///
/// | Group | Bindings |
/// |---|---|
/// | 0 | the view block (`family::frame_bytes`) |
/// | 1 | the fog block, the scene's colour copy and depth copy |
pub struct Pass {
    frame_layout: wgpu::BindGroupLayout,
    scene_layout: wgpu::BindGroupLayout,
    frame: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    params: wgpu::Buffer,
    source: String,
    pipelines: Mutex<HashMap<wgpu::TextureFormat, Arc<wgpu::RenderPipeline>>>,
    copies: Mutex<Option<Copies>>,
}

/// The floats of the fog block (`under.wgsl`'s `Under`).
const PARAM_FLOATS: usize = 8;

impl Pass {
    pub fn new(device: &wgpu::Device) -> Self {
        use wgpu::TextureViewDimension as D;
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let fs = wgpu::ShaderStages::FRAGMENT;
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("underwater view"), entries: &[uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT)] });
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("underwater scene"),
            entries: &[
                uniform(0, fs),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: D::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: D::D2, multisampled: false },
                    count: None,
                },
            ],
        });
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("underwater view"),
            size: (FRAME_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("underwater fog"),
            size: (PARAM_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("underwater view"),
            layout: &frame_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() }],
        });
        Self {
            frame_layout,
            scene_layout,
            frame,
            frame_group,
            params,
            source: format!("{}\n{}", crate::family::VIEW, WGSL),
            pipelines: Mutex::new(HashMap::new()),
            copies: Mutex::new(None),
        }
    }

    fn pipeline(&self, device: &wgpu::Device, color: wgpu::TextureFormat) -> Arc<wgpu::RenderPipeline> {
        let mut all = self.pipelines.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(color)
            .or_insert_with(|| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("underwater"), source: wgpu::ShaderSource::Wgsl(self.source.as_str().into()) });
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("underwater"),
                    bind_group_layouts: &[Some(&self.frame_layout), Some(&self.scene_layout)],
                    immediate_size: 0,
                });
                Arc::new(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("underwater"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState { format: color, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    }),
                    multiview_mask: None,
                    cache: None,
                }))
            })
            .clone()
    }

    fn copies(&self, t: &ExternalAttachments) -> (wgpu::Texture, wgpu::Texture, wgpu::BindGroup) {
        let (colour, depth) = (t.color.texture(), t.depth.texture());
        let size = colour.size();
        let formats = (colour.format(), depth.format());
        let mut held = self.copies.lock().unwrap_or_else(|e| e.into_inner());
        if !held.as_ref().is_some_and(|c| c.size == size && c.formats == formats) {
            let make = |format, label| {
                t.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            };
            let c = make(formats.0, "underwater scene colour");
            let d = make(formats.1, "underwater scene depth");
            let cv = c.create_view(&Default::default());
            let dv = d.create_view(&wgpu::TextureViewDescriptor { aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() });
            let group = t.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("underwater scene"),
                layout: &self.scene_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&cv) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&dv) },
                ],
            });
            *held = Some(Copies { size, formats, colour: c, depth: d, group });
        }
        let c = held.as_ref().expect("made");
        (c.colour.clone(), c.depth.clone(), c.group.clone())
    }

    /// The commands that fog `t`'s colour under `active` for an eye at
    /// `eye` taken to the screen at `exposure`: the colour and depth
    /// copied, then one full-screen triangle over the colour. `frame` is
    /// the view block (`family::frame_bytes`).
    pub fn encode(&self, t: &ExternalAttachments, frame: Vec<u8>, active: &Active, eye: [f32; 3], exposure: f32) -> Box<dyn Fn(&mut wgpu::CommandEncoder) + Send> {
        let device = &t.device;
        let pipeline = self.pipeline(device, t.color_format);
        let (colour_copy, depth_copy, scene) = self.copies(t);
        let frame_size = frame.len() as u64;
        let frame_staged = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("underwater view"), contents: &frame, usage: wgpu::BufferUsages::COPY_SRC });
        let block: [f32; PARAM_FLOATS] = [active.fog[0], active.fog[1], active.fog[2], active.murkiness, eye[0], eye[1], eye[2], exposure];
        let params_staged = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("underwater fog"), contents: bytemuck::cast_slice(&block), usage: wgpu::BufferUsages::COPY_SRC });
        let (frame_buffer, params, frame_group) = (self.frame.clone(), self.params.clone(), self.frame_group.clone());
        let color = t.color.clone();
        let window = t.window;
        let (colour_src, depth_src) = (t.color.texture().clone(), t.depth.texture().clone());
        Box::new(move |encoder: &mut wgpu::CommandEncoder| {
            let extent = colour_src.size();
            encoder.copy_texture_to_texture(colour_src.as_image_copy(), colour_copy.as_image_copy(), extent);
            encoder.copy_texture_to_texture(depth_src.as_image_copy(), depth_copy.as_image_copy(), extent);
            encoder.copy_buffer_to_buffer(&frame_staged, 0, &frame_buffer, 0, frame_size);
            encoder.copy_buffer_to_buffer(&params_staged, 0, &params, 0, (PARAM_FLOATS * 4) as u64);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("underwater"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &color, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("underwater").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gfx::external::clip_to_window(&mut pass, window);
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &frame_group, &[]);
            pass.set_bind_group(1, &scene, &[]);
            pass.draw(0..3, 0..1);
        })
    }
}

#[cfg(test)]
#[path = "under_tests.rs"]
mod tests;
