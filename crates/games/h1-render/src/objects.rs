//! Halo 1 object parts in the frame (docs/engine/native-render/h1-shaders.md,
//! "Objects in the frame"): the parts of a model whose material is a Halo 1
//! group, resident per model, and the stage that draws a view's parts
//! through their looks beside Halo 2's object passes.
//!
//! A model's Halo 1 parts are uploaded once at its load ([`H1Objects::add_model`]):
//! the section's streams as [`ObjectVertex`]es, the part's triangle list
//! and the look's material group (a plasma's two noise volumes, the
//! placeholder's base map). A view's draws ([`Draw`]) name a part and give
//! its palette rows; [`ObjectStage`] records them in the order given, on
//! the bound colour and depth, in one render pass of its own. The opaque
//! ones follow the objects' opaque pass; the transparent ones stand in the
//! sorted list's order between the runs of Halo 2's layer 15
//! (`game-render`'s `native_layers_glue`).
//!
//! Nothing here reads guest memory or a shader tag: the looks come from
//! `look::object_look`. A part that does not upload is refused by
//! name and draws nothing; a pass that cannot draw logs once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::look::{Family, H1Look, Role};
use super::object::{self, ObjectVertex, Part};
use super::pipeline::{self, PipelineKey};
use super::plasma;
use super::reference::plasma::Object;
use native_render::gpu::Image;
use native_render::light_gpu::TextureDim;
use native_render::passes::Pass;
use native_render::program::ViewInputs;
use native_render::surface_fog::{self, Atmosphere};
use native_render::stage::{Stage, StageWork};
use native_render::stage_images::StageSource;

/// The model program adds an opaque-only entry to the world placeholder.
pub fn source() -> String {
    format!("{}\n{}\n{}", super::source(super::PLACEHOLDER), surface_fog::WGSL, include_str!("object_fog.wgsl"))
}

/// The camera and level atmosphere belong to the view, never to the model.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ObjectAir {
    atmosphere: Atmosphere,
    eye: [f32; 4],
}

fn stage_atmosphere(pass: Pass, current: impl FnOnce() -> Option<Atmosphere>) -> Atmosphere {
    if pass == Pass::Objects {
        current().unwrap_or(surface_fog::OFF)
    } else {
        surface_fog::OFF
    }
}

/// A part by model tag, section and part index.
pub type PartKey = (u32, u16, u8);

/// One Halo 1 part of a model, as its load gives it.
pub struct PartInput {
    pub section: u16,
    pub part: u8,
    pub look: H1Look,
    pub vertices: Vec<ObjectVertex>,
    /// A triangle list over `vertices`.
    pub indices: Vec<u32>,
}

/// One part's draw in a view.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    pub key: PartKey,
    /// The record's palette rows, three per node.
    pub palette: Vec<[f32; 4]>,
    /// The object's functions and change colours a plasma reads; `None`
    /// draws it as a model with no object.
    pub object: Option<Object>,
    /// The animation time in seconds.
    pub time: f32,
    /// The eye in world space.
    pub eye: [f32; 3],
}

struct Resident {
    look: H1Look,
    part: Part,
    material: wgpu::BindGroup,
}

type Built = (PipelineKey, wgpu::TextureFormat, wgpu::TextureFormat);

/// A device's resident Halo 1 object parts and the family pipelines they
/// draw with.
pub struct H1Objects {
    device: wgpu::Device,
    parts: HashMap<PartKey, Resident>,
    plasma: plasma::Pipelines,
    plasma_sampler: wgpu::Sampler,
    layouts: pipeline::Layouts,
    opaque_frame: wgpu::BindGroupLayout,
    /// The placeholder's object draw group: the palette.
    palette: wgpu::BindGroupLayout,
    placeholder: HashMap<Built, wgpu::RenderPipeline>,
    module: Option<wgpu::ShaderModule>,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
}

impl H1Objects {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let opaque_frame = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("h1 opaque object frame"),
            entries: &[uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT), uniform(1, wgpu::ShaderStages::VERTEX)],
        });
        let palette = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("h1 object palette"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("h1 object sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            device: device.clone(),
            parts: HashMap::new(),
            plasma: plasma::Pipelines::new(device),
            plasma_sampler: plasma::sampler(device),
            layouts: pipeline::Layouts::new(device),
            opaque_frame,
            palette,
            placeholder: HashMap::new(),
            module: None,
            sampler,
            white: native_render::gpu::texture(device, queue, &Image::solid([255; 4]), "h1 object white"),
        }
    }

    /// Whether these parts live on `device`.
    pub fn on(&self, device: &wgpu::Device) -> bool {
        self.device == *device
    }

    /// Uploads model `model`'s Halo 1 parts, their bitmaps from `images`.
    /// Answers each part that did not upload, by name; those draw nothing.
    pub fn add_model(&mut self, queue: &wgpu::Queue, model: u32, parts: Vec<PartInput>, images: &mut dyn StageSource) -> Vec<String> {
        let mut refused = Vec::new();
        for p in parts {
            let what = || format!("model {model:#x} section {} part {}: halo 1 {} {:?}", p.section, p.part, p.look.group.name(), p.look.tag);
            if p.indices.is_empty() || p.vertices.is_empty() {
                refused.push(format!("{}: no triangles", what()));
                continue;
            }
            if let Some(&bad) = p.indices.iter().find(|&&i| i as usize >= p.vertices.len()) {
                refused.push(format!("{}: index {bad} past its {} vertices", what(), p.vertices.len()));
                continue;
            }
            let material = match self.material(queue, &p.look, images) {
                Ok(m) => m,
                Err(why) => {
                    refused.push(format!("{}: {why}", what()));
                    continue;
                }
            };
            let part = Part::new(&self.device, queue, &p.vertices, &p.indices);
            self.parts.insert((model, p.section, p.part), Resident { look: p.look, part, material });
        }
        refused
    }

    /// Drops model `model`'s parts (a reload or an edit).
    pub fn remove_model(&mut self, model: u32) {
        self.parts.retain(|&(m, _, _), _| m != model);
    }

    /// The look part `key` draws with, when resident.
    pub fn look(&self, key: PartKey) -> Option<&H1Look> {
        self.parts.get(&key).map(|r| &r.look)
    }

    /// How many parts are resident.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// A look's material group: a plasma's two noise volumes, else the
    /// placeholder's batch (its base map, white until the tag's reader
    /// names one, as the world's; no lightmap).
    fn material(&self, queue: &wgpu::Queue, look: &H1Look, images: &mut dyn StageSource) -> Result<wgpu::BindGroup, String> {
        let bitmap = |role| look.bitmaps.iter().find(|(r, _)| *r == role).map(|&(_, b)| b);
        match look.family {
            Family::Plasma => {
                let mut volume = |role| -> Result<wgpu::TextureView, String> {
                    let tag = bitmap(role).ok_or_else(|| format!("its {role:?} map names no bitmap"))?;
                    let image = images
                        .layered(tag, 0)
                        .ok_or_else(|| format!("its {role:?} map {tag:?} does not decode as a volume"))?;
                    if image.dim != TextureDim::D3 {
                        return Err(format!("its {role:?} map {tag:?} is a {:?}, not a volume", image.dim));
                    }
                    Ok(native_render::light_gpu::layered_texture(&self.device, queue, &image, "h1 plasma noise"))
                };
                let (a, b) = (volume(Role::NoiseA)?, volume(Role::NoiseB)?);
                Ok(plasma::material_group(&self.device, &self.plasma.layouts, &a, &b, &self.plasma_sampler))
            }
            Family::Placeholder => {
                let base = match bitmap(Role::Base) {
                    Some(tag) => {
                        let image = images.image(0, tag, 0).ok_or_else(|| format!("its base map {tag:?} does not decode"))?;
                        native_render::gpu::texture(&self.device, queue, &image, "h1 object base")
                    }
                    None => self.white.clone(),
                };
                // No lightmap: the part draws unlit (`flags.x` 0).
                let mut flags = look.uniforms.flags;
                flags[0] = 0.0;
                let uniform = self.buffer(queue, "h1 object batch", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&flags));
                Ok(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("h1 object batch"),
                    layout: &self.layouts.batch,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&base) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.white) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    ],
                }))
            }
        }
    }

    fn buffer(&self, queue: &wgpu::Queue, label: &str, usage: wgpu::BufferUsages, bytes: &[u8]) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (bytes.len() as u64).max(16),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, bytes);
        buffer
    }

    /// The placeholder's object pipeline of `key` over these formats.
    fn placeholder_pipeline(&mut self, key: &PipelineKey, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        let built = (*key, color, depth);
        if let Some(p) = self.placeholder.get(&built) {
            return p.clone();
        }
        let device = &self.device;
        let module = self.module.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("h1 placeholder objects"),
                source: wgpu::ShaderSource::Wgsl(source().into()),
            })
        });
        let frame = if key.transparent { &self.layouts.frame } else { &self.opaque_frame };
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("h1 object layout"),
            bind_group_layouts: &[Some(frame), Some(&self.layouts.batch), Some(&self.palette)],
            immediate_size: 0,
        });
        let attributes = object::vertex_attributes();
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("h1 placeholder object"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(if key.transparent { "vs_object" } else { "vs_opaque_object" }),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ObjectVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(if key.transparent { "fs_main" } else { "fs_opaque_object" }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color,
                    blend: key.blend.map(super::blend::state),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState { cull_mode: key.cull, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth,
                depth_write_enabled: Some(key.depth_write),
                depth_compare: Some(key.depth_compare),
                stencil: wgpu::StencilState::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.placeholder.insert(built, pipeline.clone());
        pipeline
    }

    /// `draws` as commands on `color` and `depth` (of `formats`) under
    /// `view`: one render pass, the draws in the order given. A draw whose
    /// part is not resident, or whose family has no object pipeline, is
    /// refused by name (logged once) and the rest draw.
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        formats: (wgpu::TextureFormat, wgpu::TextureFormat),
        view: &ViewInputs,
        draws: &[Draw],
    ) -> Encoded {
        self.encode_with_atmosphere(queue, color, depth, formats, view, draws, surface_fog::OFF, None)
    }

    /// As [`Self::encode`], with the view's atmosphere on opaque scene parts.
    /// All draws in a view share the camera position from its draw walk.
    /// `window`: the split view's window the pass is clipped to
    /// (`ExternalAttachments::window`).
    #[allow(clippy::too_many_arguments)]
    pub fn encode_with_atmosphere(
        &mut self,
        queue: &wgpu::Queue,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        formats: (wgpu::TextureFormat, wgpu::TextureFormat),
        view: &ViewInputs,
        draws: &[Draw],
        atmosphere: Atmosphere,
        window: Option<gfx::ScissorRect>,
    ) -> Encoded {
        let frame_bytes = native_render::family::frame_bytes(view);
        let frame_buffer = self.buffer(queue, "h1 object frame", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&frame_bytes));
        let frame_group = |layout: &wgpu::BindGroupLayout| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("h1 object frame"),
                layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame_buffer.as_entire_binding() }],
            })
        };
        let frames = [frame_group(&self.layouts.frame), frame_group(&self.plasma.layouts.frame)];
        let mut opaque_frame = None;
        let mut recorded = Vec::with_capacity(draws.len());
        for d in draws {
            let Some(resident) = self.parts.get(&d.key) else {
                logging::warn_once!(target: "native_render", "halo 1 object part {:?} is not resident: it draws nothing", d.key);
                continue;
            };
            let (look, material, part) = (resident.look.clone(), resident.material.clone(), resident.part.clone());
            let (pipeline, frame, group) = match look.family {
                Family::Plasma => {
                    let Some(params) = look.plasma.as_ref() else {
                        logging::warn_once!(target: "native_render", "halo 1 spla {:?} has no numbers: it draws nothing", look.tag);
                        continue;
                    };
                    let inputs = plasma::Inputs { object: d.object, time: d.time, eye: d.eye, palette: &d.palette };
                    let group = plasma::draw_group(&self.device, queue, &self.plasma.layouts, params, &inputs);
                    let Some(pipeline) = self.plasma.get(&self.device, &look, formats.0, formats.1).cloned() else { continue };
                    (pipeline, frames[1].clone(), group)
                }
                Family::Placeholder => {
                    let palette = self.buffer(queue, "h1 object palette", wgpu::BufferUsages::STORAGE, bytemuck::cast_slice(&d.palette));
                    let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("h1 object palette"),
                        layout: &self.palette,
                        entries: &[wgpu::BindGroupEntry { binding: 0, resource: palette.as_entire_binding() }],
                    });
                    let frame = if look.key.transparent {
                        &frames[0]
                    } else {
                        opaque_frame.get_or_insert_with(|| {
                            let [x, y, z] = d.eye;
                            let air = ObjectAir { atmosphere, eye: [x, y, z, 0.0] };
                            let buffer = self.buffer(queue, "h1 object air", wgpu::BufferUsages::UNIFORM, bytemuck::bytes_of(&air));
                            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                                label: Some("h1 opaque object frame"),
                                layout: &self.opaque_frame,
                                entries: &[
                                    wgpu::BindGroupEntry { binding: 0, resource: frame_buffer.as_entire_binding() },
                                    wgpu::BindGroupEntry { binding: 1, resource: buffer.as_entire_binding() },
                                ],
                            })
                        })
                    };
                    (self.placeholder_pipeline(&look.key, formats.0, formats.1), frame.clone(), group)
                }
            };
            recorded.push(Recorded { pipeline, frame, material, group, part });
        }
        let count = recorded.len();
        let (color, depth) = (color.clone(), depth.clone());
        let stencil = formats.1.has_stencil_aspect();
        Encoded {
            draws: count,
            commands: Box::new(move |encoder: &mut wgpu::CommandEncoder| {
                if recorded.is_empty() {
                    return;
                }
                fn keep<V>() -> wgpu::Operations<V> {
                    wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
                }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("h1 objects"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: keep(),
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth,
                        depth_ops: Some(keep()),
                        stencil_ops: stencil.then(keep),
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                gfx::external::clip_to_window(&mut pass, window);
                for r in &recorded {
                    plasma::record(&mut pass, &r.pipeline, &r.frame, &r.material, &r.group, &r.part);
                }
            }),
        }
    }
}

/// One draw's pipeline, groups and buffers, owned so the commands can run
/// after the stage's record.
struct Recorded {
    pipeline: wgpu::RenderPipeline,
    frame: wgpu::BindGroup,
    material: wgpu::BindGroup,
    group: wgpu::BindGroup,
    part: Part,
}

/// [`H1Objects::encode`]'s answer: how many draws it records, and the
/// commands that record them.
pub struct Encoded {
    pub draws: usize,
    pub commands: Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>,
}

/// A device's Halo 1 object parts, shared by the load that uploads them
/// and the stages that draw them.
pub type Shared = Arc<Mutex<Option<H1Objects>>>;

/// A view's Halo 1 object draws at their place in the frame: after the
/// objects' opaque pass (the opaque looks), or at a transparent's place
/// in the sorted list.
pub struct ObjectStage {
    pub objects: Shared,
    pub draws: Vec<Draw>,
    /// The `render.toggle` pass the draws belong to.
    pub pass: native_render::passes::Pass,
}

impl Stage for ObjectStage {
    fn name(&self) -> &'static str {
        "h1 objects"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(self.pass)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let nothing = || StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) });
        if !native_render::passes::drawn(self.pass) || self.draws.is_empty() {
            return nothing();
        }
        if native_render::program::drawing_multiview() {
            logging::warn_once!(target: "native_render", "halo 1 object parts are not drawn in a multiview pass yet");
            return nothing();
        }
        let mut guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        let Some(objects) = guard.as_mut().filter(|o| o.on(&t.device)) else {
            logging::warn_once!(target: "native_render", "halo 1 object parts are not resident on this device: they draw nothing");
            return nothing();
        };
        let atmosphere = stage_atmosphere(self.pass, surface_fog::current);
        let encoded = objects.encode_with_atmosphere(
            &t.queue, &t.color, &t.depth, (t.color_format, t.depth_format), view, &self.draws, atmosphere, t.window,
        );
        StageWork::Encoded(ExternalEncoded {
            ranges: 0,
            draws: encoded.draws,
            passes: usize::from(encoded.draws > 0),
            commands: encoded.commands,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h1_objects_only_the_opaque_scene_resolves_the_atmosphere() {
        for pass in [Pass::FirstPerson, Pass::TransparentObjects] {
            assert_eq!(stage_atmosphere(pass, || panic!("unexpected provider call")), surface_fog::OFF);
        }
        assert_eq!(stage_atmosphere(Pass::Objects, || None), surface_fog::OFF);
        let rows = [[1.0; 4]; 7];
        assert_eq!(stage_atmosphere(Pass::Objects, || Some(rows)), rows);
        assert_eq!(std::mem::size_of::<ObjectAir>(), 8 * 16);
    }
}
