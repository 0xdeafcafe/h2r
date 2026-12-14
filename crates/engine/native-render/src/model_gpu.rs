//! Render models on the GPU: each model's vertices, indices and inverse
//! rest frames uploaded once when it is added; per view one write of the
//! drawn objects' node matrices and instance records, and one render pass
//! into the game's own colour target and depth with an indexed draw per
//! (object, part), skinned in the vertex shader (`models.wgsl`).

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};

use crate::camera::{Mat4, RenderCamera};
use crate::cull::Frustum;
use crate::gpu::{DepthRule, Image, PassViewport};
use crate::instances::{FrameObjects, InstanceRecord, ObjectInput, pack};
use crate::model::{Model, ModelVertex, NodeMatrix};

const SHADER: &str = include_str!("models.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FrameUniform {
    view_proj: Mat4,
    depth: [f32; 4],
    ambient: [f32; 4],
    light: [f32; 4],
    /// The depth offset in world units: x its units, y its slope's scale.
    offset: [f32; 4],
}

/// The fixed lighting of the first cut (docs: "Shading"): ambient and one
/// directional light from above and to the side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    pub ambient: [f32; 3],
    /// Towards the light, world space.
    pub direction: [f32; 3],
    pub diffuse: f32,
}

impl Lighting {
    pub const DEFAULT: Self = Self {
        ambient: [0.45, 0.45, 0.45],
        direction: [0.36, 0.48, 0.8],
        diffuse: 0.65,
    };
}

struct GpuModel {
    /// The model without its vertices and indices (draws, inverse frames).
    model: Model,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Per model-local material.
    materials: HashMap<u16, wgpu::BindGroup>,
    /// A light a vertex, RGBA8 ([`GpuModels::set_vertex_light`]): all zero
    /// (alpha 0: none, lit by the frame's light) until one is set.
    light: wgpu::Buffer,
    /// How many vertices the vertex buffer holds.
    vertex_count: usize,
}

/// A vertex's own light as the stream holds it: `rgb` (the multiplier of
/// its base map, 0 to 2) at half range, alpha 1 (`models.wgsl`, `fs_main`).
pub fn vertex_light(rgb: [f32; 3]) -> [u8; 4] {
    let half = |v: f32| (v.max(0.0) * 0.5 * 255.0 + 0.5).min(255.0) as u8;
    [half(rgb[0]), half(rgb[1]), half(rgb[2]), 255]
}

/// What `models.wgsl` lights a fragment with, on the CPU (for tests and
/// reports): the frame's ambient plus its diffuse times the facing term,
/// times a vertex's own light where it has one (`light`, the stream's
/// decoded rgb, 0 to 2). A vertex with its own light takes the facing term
/// relative to level ground under the same light (`facing / max(direction.z,
/// 0.25)`, at most 2), so level ground draws the vertex's light whole when
/// the ambient and the diffuse sum to one.
pub fn lit(lighting: &Lighting, normal: [f32; 3], light: Option<[f32; 3]>) -> [f32; 3] {
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    let mut lit = lighting.ambient;
    if len > 1e-6 {
        let d = lighting.direction;
        let facing = ((normal[0] * d[0] + normal[1] * d[1] + normal[2] * d[2]) / len).max(0.0);
        let term = match light {
            Some(_) => (facing / d[2].max(0.25)).min(2.0),
            None => facing,
        };
        lit = lit.map(|a| a + lighting.diffuse * term);
    }
    match light {
        Some(own) => std::array::from_fn(|k| lit[k] * own[k]),
        None => lit,
    }
}

fn render_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layouts: [&wgpu::BindGroupLayout; 3],
    color: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    overdraw: bool,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("native models"),
        bind_group_layouts: &[Some(layouts[0]), Some(layouts[1]), Some(layouts[2])],
        immediate_size: 0,
    });
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x2, 2 => Float32x3, 3 => Uint8x4, 4 => Float32x4
    ];
    let light = wgpu::vertex_attr_array![5 => Unorm8x4];
    gfx::churn::create_render_pipeline(device, &wgpu::RenderPipelineDescriptor {
        label: Some("native models"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ModelVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                }),
                // The vertex's own light (`GpuModels::set_vertex_light`).
                Some(wgpu::VertexBufferLayout {
                    array_stride: 4,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &light,
                }),
            ],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            // S: the models' winding is not checked yet; draw both.
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth,
            // Overdraw counts every write: no depth test, no depth write.
            depth_write_enabled: Some(!overdraw),
            depth_compare: Some(if overdraw { wgpu::CompareFunction::Always } else { wgpu::CompareFunction::LessEqual }),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: color,
                blend: overdraw.then_some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::REPLACE,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The frame uniform's offset row for `offset`.
fn frame_offset(offset: Option<crate::pass_state::DepthOffset>) -> [f32; 4] {
    offset.map_or([0.0; 4], |o| [o.units, o.slope, 0.0, 0.0])
}

/// Every model uploaded so far and the current view's objects.
pub struct GpuModels {
    models: Vec<GpuModel>,
    frame: wgpu::Buffer,
    nodes: wgpu::Buffer,
    instances: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    frame_layout: wgpu::BindGroupLayout,
    model_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    shader: wgpu::ShaderModule,
    /// Per colour and depth format, and whether it counts overdraw.
    pipelines: HashMap<(wgpu::TextureFormat, wgpu::TextureFormat, bool), wgpu::RenderPipeline>,
    /// The debug mode this pass draws in, when not the view's
    /// ([`crate::debug_mode::current`]): a test's own.
    pub debug_mode: Option<crate::debug_mode::DebugMode>,
    /// The mode the last [`prepare`](Self::prepare) drew.
    drawing: crate::debug_mode::DebugMode,
    current: FrameObjects,
    pub lighting: Lighting,
    /// A polygon offset every draw takes, in world units
    /// (`pass_state::DepthOffset`, as the structure's passes take theirs):
    /// units plus slope times the fragment's slope in view distance, added
    /// to the stored W depth. Negative draws nearer. `None` is none.
    pub depth_offset: Option<crate::pass_state::DepthOffset>,
    /// Per model, the boxes its draws are culled by (`set_part_boxes`).
    part_boxes: HashMap<u32, Vec<crate::instances::PartBox>>,
}

fn texture(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: image.width.max(1),
        height: image.height.max(1),
        depth_or_array_layers: 1,
    };
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native model base"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gfx::churn::upload_bytes(image.rgba.len());
    queue.write_texture(
        t.as_image_copy(),
        &image.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size.width),
            rows_per_image: Some(size.height),
        },
        size,
    );
    t.create_view(&wgpu::TextureViewDescriptor::default())
}

fn storage(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(64),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl GpuModels {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native models frame"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage_entry(1),
                storage_entry(2),
            ],
        });
        let model_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native models model"),
            entries: &[storage_entry(0)],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native models material"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let frame = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
            label: Some("native models frame"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let nodes = storage(device, "native models nodes", 64 * 64 * 0x34);
        let instances = storage(device, "native models instances", 256 * 16);
        let frame_group = Self::frame_group(device, &frame_layout, &frame, &nodes, &instances);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("native models"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white = texture(device, queue, &Image::solid([255; 4]));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("native models"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        Self {
            models: Vec::new(),
            frame,
            nodes,
            instances,
            frame_group,
            frame_layout,
            model_layout,
            material_layout,
            sampler,
            white,
            shader,
            pipelines: HashMap::new(),
            debug_mode: None,
            drawing: crate::debug_mode::DebugMode::Lit,
            current: FrameObjects::default(),
            lighting: Lighting::DEFAULT,
            depth_offset: None,
            part_boxes: HashMap::new(),
        }
    }

    fn frame_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        frame: &wgpu::Buffer,
        nodes: &wgpu::Buffer,
        instances: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("native models frame"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: nodes.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: instances.as_entire_binding(),
                },
            ],
        })
    }

    /// Uploads `model` once; `base_map` gives a model-local material's base
    /// map (`None` draws white). Returns its index for [`ObjectInput::model`].
    pub fn add_model(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        model: Model,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
    ) -> u32 {
        let uploaded = self.upload(device, queue, model, base_map);
        self.models.push(uploaded);
        self.models.len() as u32 - 1
    }

    /// The boxes `index`'s draws are culled by, each frame in `prepare`,
    /// beside the object's sphere: for a model whose vertices are in world
    /// space under one identity node (`instances::part_boxes`).
    pub fn set_part_boxes(&mut self, index: u32, boxes: Vec<crate::instances::PartBox>) {
        self.part_boxes.insert(index, boxes);
    }

    /// Uploads `model` in place of model `index`, which keeps its index: a
    /// live edit's model decoded again from the edited map
    /// (docs/apps/studio/realtime-edits.md, "The native refresh"). The next
    /// [`GpuModels::prepare`] draws it; one prepared before draws the old
    /// model's tables against the new buffers, so prepare again. False,
    /// changing nothing, when there is no model `index`.
    pub fn replace_model(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        index: u32,
        model: Model,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
    ) -> bool {
        if index as usize >= self.models.len() {
            return false;
        }
        let uploaded = self.upload(device, queue, model, base_map);
        self.models[index as usize] = uploaded;
        true
    }

    fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut model: Model,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
    ) -> GpuModel {
        let init = |label, contents: &[u8], usage| {
            gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let mut verts = model.palette_vertices();
        model.vertices = Vec::new();
        if verts.is_empty() {
            verts.push(ModelVertex::default());
        }
        let mut idx = std::mem::take(&mut model.indices);
        if idx.is_empty() {
            idx.push(0);
        }
        let mut inv = model.inverse_binds.clone();
        if inv.is_empty() {
            inv.push(NodeMatrix::IDENTITY);
        }
        let vertices = init("native model vertices", bytemuck::cast_slice(&verts), wgpu::BufferUsages::VERTEX);
        let vertex_count = verts.len();
        let light = init("native model vertex light", &vec![0u8; 4 * vertex_count], wgpu::BufferUsages::VERTEX);
        let indices = init("native model indices", bytemuck::cast_slice(&idx), wgpu::BufferUsages::INDEX);
        let inverses = init("native model inverses", bytemuck::cast_slice(&inv), wgpu::BufferUsages::STORAGE);
        let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("native model"),
            layout: &self.model_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: inverses.as_entire_binding(),
            }],
        });
        let mut materials = HashMap::new();
        for m in model.materials() {
            let view = base_map(m).map_or_else(|| self.white.clone(), |i| texture(device, queue, &i));
            materials.insert(m, self.material_group(device, &view));
        }
        GpuModel {
            model,
            vertices,
            indices,
            group,
            materials,
            light,
            vertex_count,
        }
    }

    /// Gives model `index` a light a vertex, in the model's vertex order
    /// ([`vertex_light`] makes one): a vertex whose alpha is 255 draws its
    /// base map times its own rgb times two, shaped by the frame's light
    /// ([`lit`]), in place of the frame's light alone. False, changing
    /// nothing, when there is no model `index` or `light` is not one a
    /// vertex.
    pub fn set_vertex_light(&mut self, device: &wgpu::Device, index: u32, light: &[[u8; 4]]) -> bool {
        let Some(m) = self.models.get_mut(index as usize) else { return false };
        if light.len() != m.vertex_count {
            return false;
        }
        m.light = gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("native model vertex light"),
            contents: bytemuck::cast_slice(light),
            usage: wgpu::BufferUsages::VERTEX,
        });
        true
    }

    fn material_group(&self, device: &wgpu::Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
        gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("native model material"),
            layout: &self.material_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// The model added as `model` (draw tables, inverse frames).
    pub fn model(&self, model: u32) -> Option<&Model> {
        self.models.get(model as usize).map(|m| &m.model)
    }

    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// The view: packs and culls `objects`, writes the uniform, the node
    /// matrices and the instance records (growing their buffers when
    /// needed). Returns what was packed (draws, culled, mismatched).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        camera: &RenderCamera,
        depth: DepthRule,
        objects: &[ObjectInput<'_>],
    ) -> &FrameObjects {
        let view_proj = camera.view_projection();
        // An eye's objects are kept by the draw's cull cover, not the eye alone.
        let frustum = Frustum::from_view_projection(&crate::immersive::cull_camera_for(*camera).view_projection());
        let models = &self.models;
        self.current = pack(&|i: u32| models.get(i as usize).map(|m| &m.model), objects, Some(&frustum));
        if !self.part_boxes.is_empty() {
            let boxes = &self.part_boxes;
            crate::instances::cull_parts(&mut self.current, &|i| boxes.get(&i).map(Vec::as_slice), &frustum);
        }
        if crate::immersive::headset_draw() {
            crate::vr_cull::note_objects(objects.len(), self.current.culled as usize);
        }
        let l = self.lighting;
        self.drawing = self.debug_mode.unwrap_or_else(crate::debug_mode::current);
        let u = FrameUniform {
            view_proj,
            depth: [depth.full_scale, 1.0 / camera.far, f32::from(u8::from(depth.floor)), self.drawing.code()],
            ambient: [l.ambient[0], l.ambient[1], l.ambient[2], 1.0],
            light: [l.direction[0], l.direction[1], l.direction[2], l.diffuse],
            offset: frame_offset(self.depth_offset),
        };
        uploads.write(&self.frame, 0, bytemuck::bytes_of(&u));
        let node_bytes: &[u8] = bytemuck::cast_slice(&self.current.nodes);
        let inst_bytes: &[u8] = bytemuck::cast_slice(&self.current.instances);
        let mut regroup = false;
        if node_bytes.len() as u64 > self.nodes.size() {
            self.nodes = storage(device, "native models nodes", (node_bytes.len() as u64).next_power_of_two());
            regroup = true;
        }
        if inst_bytes.len() as u64 > self.instances.size() {
            self.instances = storage(device, "native models instances", (inst_bytes.len() as u64).next_power_of_two());
            regroup = true;
        }
        if regroup {
            self.frame_group = Self::frame_group(device, &self.frame_layout, &self.frame, &self.nodes, &self.instances);
        }
        if !node_bytes.is_empty() {
            uploads.write(&self.nodes, 0, node_bytes);
        }
        if !inst_bytes.is_empty() {
            uploads.write(&self.instances, 0, inst_bytes);
        }
        &self.current
    }

    fn pipeline(&mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) {
        let (shader, layouts) = (&self.shader, [&self.frame_layout, &self.model_layout, &self.material_layout]);
        let overdraw = self.drawing == crate::debug_mode::DebugMode::Overdraw;
        self.pipelines.entry((color, depth, overdraw)).or_insert_with(|| {
            render_pipeline(device, shader, layouts, color, depth, overdraw)
        });
    }

    /// Records the pass for the last [`prepare`](Self::prepare): loads and
    /// keeps the target and depth, one indexed draw per (object, part).
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        viewport: PassViewport,
    ) -> usize {
        if self.current.draws.is_empty() {
            return 0;
        }
        self.pipeline(device, color_format, depth_format);
        let pipeline = &self.pipelines[&(color_format, depth_format, self.drawing == crate::debug_mode::DebugMode::Overdraw)];
        let keep = wgpu::Operations {
            load: wgpu::LoadOp::Load,
            store: wgpu::StoreOp::Store,
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native models"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: keep,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: depth_format.has_stencil_aspect().then_some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: gfx::timing::pass_stamps("native models").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(viewport.x, viewport.y, viewport.width, viewport.height, 0.0, 1.0);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.frame_group, &[]);
        let mut bound: Option<(u32, Option<u16>)> = None;
        let mut recorded = 0;
        for d in &self.current.draws {
            let Some(m) = self.models.get(d.model as usize) else { continue };
            let Some(group) = m.materials.get(&d.material) else { continue };
            if bound.map(|b| b.0) != Some(d.model) {
                pass.set_vertex_buffer(0, m.vertices.slice(..));
                pass.set_vertex_buffer(1, m.light.slice(..));
                pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_bind_group(1, &m.group, &[]);
                bound = Some((d.model, None));
            }
            if bound.and_then(|b| b.1) != Some(d.material) {
                pass.set_bind_group(2, group, &[]);
                bound = Some((d.model, Some(d.material)));
            }
            pass.draw_indexed(d.first_index..d.first_index + d.index_count, 0, d.instance..d.instance + 1);
            recorded += 1;
        }
        recorded
    }
}

/// The record layout the shader reads (checked against `models.wgsl`).
pub const INSTANCE_RECORD_SIZE: usize = std::mem::size_of::<InstanceRecord>();

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pass_state::DepthOffset;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn a_vertex_with_no_light_of_its_own_is_lit_by_the_frames_light_as_before() {
        let l = Lighting { ambient: [0.2, 0.3, 0.4], direction: [0.0, 0.6, 0.8], diffuse: 0.5 };
        assert!(near(lit(&l, [0.0, 0.0, 1.0], None), [0.6, 0.7, 0.8]));
        assert!(near(lit(&l, [0.0, 0.0, -2.0], None), [0.2, 0.3, 0.4]), "facing away: the ambient");
        assert!(near(lit(&l, [0.0; 3], None), [0.2, 0.3, 0.4]), "no normal: the ambient");
        let flat = Lighting { ambient: [1.0; 3], direction: Lighting::DEFAULT.direction, diffuse: 0.0 };
        assert!(near(lit(&flat, [1.0, 0.0, 0.0], None), [1.0; 3]), "draft is flat");
    }

    #[test]
    fn level_ground_draws_a_vertex_s_own_light_whole_and_a_slope_follows_the_light() {
        // Ambient and diffuse sum to one: level ground is the light itself.
        let l = Lighting { ambient: [0.5; 3], direction: [0.6, 0.0, 0.8], diffuse: 0.5 };
        let own = [0.8, 0.6, 0.4];
        assert!(near(lit(&l, [0.0, 0.0, 1.0], Some(own)), own));
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let towards = lit(&l, [s, 0.0, s], Some(own));
        let away = lit(&l, [-s, 0.0, s], Some(own));
        assert!(towards[0] > own[0] && away[0] < own[0], "{towards:?} {away:?}");
        // The facing term is at most twice level ground's, however low the light.
        let low = Lighting { ambient: [0.5; 3], direction: [0.995, 0.0, 0.1], diffuse: 0.5 };
        assert!(near(lit(&low, [1.0, 0.0, 0.0], Some([1.0; 3])), [1.5; 3]));
        // A light that has set (diffuse 0) leaves the ambient share.
        let night = Lighting { ambient: [0.5; 3], direction: [0.0, 0.0, 1.0], diffuse: 0.0 };
        assert!(near(lit(&night, [0.0, 0.0, 1.0], Some(own)), [0.4, 0.3, 0.2]));
    }

    #[test]
    fn a_vertex_light_is_stored_at_half_range_with_alpha_one() {
        assert_eq!(vertex_light([0.0, 1.0, 2.0]), [0, 128, 255, 255]);
        assert_eq!(vertex_light([-1.0, 4.0, 0.5]), [0, 255, 64, 255], "held to 0 to 2");
    }

    #[test]
    fn a_depth_offset_is_the_frame_uniforms_offset_row_and_none_is_zero() {
        assert_eq!(frame_offset(None), [0.0; 4]);
        assert_eq!(frame_offset(Some(DepthOffset { units: -0.01, slope: -1.0 })), [-0.01, -1.0, 0.0, 0.0]);
        // The uniform stays a whole number of vec4 rows.
        assert_eq!(std::mem::size_of::<FrameUniform>() % 16, 0);
    }
}
