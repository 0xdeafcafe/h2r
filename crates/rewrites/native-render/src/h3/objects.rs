//! Halo 3 object parts in the frame (docs/tools/h3/materials.md, "Object
//! materials"): the parts of a model whose material is a stored Halo 3
//! shader, resident per model, and the stage that draws a view's parts
//! through the standard family beside Halo 2's object passes, as Halo 1's
//! object parts draw (`h1::objects`).
//!
//! A model's parts upload once at its load ([`H3Objects::add_model`]): the
//! section's streams as [`ObjectVertex`]es (up to four nodes a vertex) and
//! the part's triangle list. A part's material group is made at its first
//! draw from the level's maps ([`Level`]): the maps live in the BSP's
//! texture pack, which the world installs when its BSP loads, after the
//! models may have. A view's draws ([`Draw`]) give a part's palette rows
//! and the object's light probe ([`super::probe`]); [`ObjectStage`] records
//! them on the bound colour and depth in one render pass.
//!
//! The family's fragment stage is the world's (`standard.wgsl`): the batch
//! says object (`params.y` 3) and the vertex stage (`object.wgsl`)
//! hands every vertex the probe, so the pixel lights the probe's SH at its
//! normal (`reference::probe_irradiance`). Exposure and the tone curve are
//! the world's camera block.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use bytemuck::{Pod, Zeroable};
use content::lightmap_bundle::Bundle;
use content::texture_pack::{Curve, Pack};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use tags::h3_shader::Family;

use super::probe::{Probe, Probes};
use super::world::{self, Camera, Defaults, H3Look, Layouts, MapCache};
use crate::gpu::Image;
use crate::object_streams::{self, Attribute, StreamData, StreamElement};
use crate::program::ViewInputs;
use crate::stage::{Stage, StageWork};

/// A part by model tag, section and part index.
pub type PartKey = (u32, u16, u8);

/// One vertex of an object part as the family reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ObjectVertex {
    /// Model space, decompressed.
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub binormal: [f32; 3],
    pub tangent: [f32; 3],
    pub uv: [f32; 2],
    /// Palette indices of the nodes that move it.
    pub nodes: [u32; 4],
    /// Their weights, summing to 1.
    pub weights: [f32; 4],
}

/// The semantics the family declares, one per [`ObjectVertex`] attribute
/// in order: position, normal, binormal, tangent, texture coordinate,
/// node indices, node weights ([`object_streams::semantic_name`]).
pub const SEMANTICS: [u16; 7] = [0, 4, 5, 6, 3, 1, 2];

/// The vertex attributes of [`ObjectVertex`], at shader locations 0 to 6.
pub fn vertex_attributes() -> [wgpu::VertexAttribute; 7] {
    use std::mem::offset_of as at;
    let attribute = |format, offset, shader_location| wgpu::VertexAttribute { format, offset: offset as u64, shader_location };
    [
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, position), 0),
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, normal), 1),
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, binormal), 2),
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, tangent), 3),
        attribute(wgpu::VertexFormat::Float32x2, at!(ObjectVertex, uv), 4),
        attribute(wgpu::VertexFormat::Uint32x4, at!(ObjectVertex, nodes), 5),
        attribute(wgpu::VertexFormat::Float32x4, at!(ObjectVertex, weights), 6),
    ]
}

/// The components an attribute of `format` stores.
fn components(format: Attribute) -> usize {
    match format {
        Attribute::Float(n) | Attribute::PByte(n) | Attribute::Short(n) | Attribute::NormShort(n) => usize::from(n),
        Attribute::NormPacked3 => 3,
        Attribute::Colour => 4,
    }
}

/// The palette index an attribute value names: a byte attribute is stored
/// over 255, the others as they are.
fn index(format: Attribute, v: f32) -> u32 {
    let raw = if matches!(format, Attribute::PByte(_)) { v * 255.0 } else { v };
    raw.round().max(0.0) as u32
}

/// A vertex's node weights from the stored element of `format`: one or two
/// stored weights are the first node's and its complement the second's
/// (Halo 2's two-node skin); three or four are each node's, scaled to sum
/// to 1 (bytes round to a sum near 255).
fn weights(format: Attribute, w: [f32; 4]) -> [f32; 4] {
    let n = components(format);
    if n <= 2 {
        return [w[0], 1.0 - w[0], 0.0, 0.0];
    }
    let mut out = [0.0; 4];
    out[..n.min(4)].copy_from_slice(&w[..n.min(4)]);
    let sum: f32 = out.iter().sum();
    if sum > 0.0 { out.map(|v| v / sum) } else { [1.0, 0.0, 0.0, 0.0] }
}

/// The `count` vertices of a section, read through `formats` (each
/// stream's elements, in the streams' order) and `decompression` (the
/// section's rows: position `v * rows[0] + rows[1]`, texture coordinate
/// `uv * rows[2].xy + rows[2].zw`), as `h1::object::vertices` reads them.
/// A section with no node indices moves with palette index 0, weight 1;
/// one with no tangent frame gets one about its normal.
pub fn vertices(
    streams: &[Option<StreamData<'_>>],
    formats: &[Vec<StreamElement>],
    count: usize,
    decompression: &[[f32; 4]; 3],
) -> Result<Vec<ObjectVertex>, String> {
    let declaration = object_streams::declaration(&SEMANTICS, formats);
    let per = declaration.len();
    let expanded = object_streams::expand(&declaration, streams, count)?;
    let slot = |register: u8| declaration.iter().position(|e| e.register == register);
    let format = |register: u8| declaration.iter().find(|e| e.register == register).map(|e| e.format);
    let [scale, shift, tex] = *decompression;
    let mut out = Vec::with_capacity(count);
    for v in 0..count {
        let row = &expanded[v * per..(v + 1) * per];
        let get = |register: u8| slot(register).map(|k| row[k]);
        let mut vertex = ObjectVertex { weights: [1.0, 0.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0], ..Default::default() };
        if let Some(p) = get(0) {
            vertex.position = [0, 1, 2].map(|i| p[i] * scale[i] + shift[i]);
        }
        if let Some(n) = get(1) {
            vertex.normal = [n[0], n[1], n[2]];
        }
        match (get(2), get(3)) {
            (Some(b), Some(t)) => {
                vertex.binormal = [b[0], b[1], b[2]];
                vertex.tangent = [t[0], t[1], t[2]];
            }
            _ => (vertex.tangent, vertex.binormal) = frame_about(vertex.normal),
        }
        if let Some(t) = get(4) {
            vertex.uv = [t[0] * tex[0] + tex[2], t[1] * tex[1] + tex[3]];
        }
        if let (Some(n), Some(f)) = (get(5), format(5)) {
            let k = components(f).min(4);
            for i in 0..k {
                vertex.nodes[i] = index(f, n[i]);
            }
            if let (Some(w), Some(wf)) = (get(6), format(6)) {
                vertex.weights = weights(wf, w);
            } else if k > 1 {
                // Nodes with no weights: an even share each.
                vertex.weights = std::array::from_fn(|i| if i < k { 1.0 / k as f32 } else { 0.0 });
            }
        }
        out.push(vertex);
    }
    Ok(out)
}

/// A tangent and binormal about `n`: any frame, for a section with none
/// (its bump map then turns about an arbitrary axis).
fn frame_about(n: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let up = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let t = cross(up, n);
    let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt().max(1e-12);
    let t = t.map(|v| v / l);
    (t, cross(n, t))
}

/// One Halo 3 part of a model, as its load gives it.
pub struct PartInput {
    pub section: u16,
    pub part: u8,
    pub look: H3Look,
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
    /// The object's light probe.
    pub probe: Probe,
}

/// The level the parts draw in: the BSP's texture pack, its Halo 3
/// lightmap bundle and the probes made from it. The world installs it when
/// a BSP with Halo 3 materials loads ([`install_level`]).
pub struct Level {
    /// Raised by each install: the parts' material groups are made again.
    pub generation: u64,
    pub pack: Option<Arc<Pack>>,
    pub bundle: Option<Arc<Bundle>>,
    pub probes: Probes,
}

static LEVEL: RwLock<Option<Arc<Level>>> = RwLock::new(None);
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Installs the loaded BSP's level (its pack, bundle and probes), or
/// removes it (`None`, a BSP with no Halo 3 material).
pub fn install_level(pack: Option<Arc<Pack>>, bundle: Option<Arc<Bundle>>, probes: Probes) {
    let generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    *LEVEL.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(Level { generation, pack, bundle, probes }));
}

/// Removes the installed level.
pub fn remove_level() {
    *LEVEL.write().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The installed level, if any.
pub fn level() -> Option<Arc<Level>> {
    LEVEL.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The probe at `point` in the installed level; white light with none.
pub fn probe_at(point: [f32; 3]) -> Probe {
    level().map_or_else(super::probe::white, |l| l.probes.at(point))
}

/// A part's vertices and its triangle-list indices on the GPU.
#[derive(Clone)]
struct Part {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

struct Resident {
    look: H3Look,
    part: Part,
}

type Built = (wgpu::TextureFormat, wgpu::TextureFormat);

/// A device's resident Halo 3 object parts and the family pipeline they
/// draw with.
pub struct H3Objects {
    device: wgpu::Device,
    parts: HashMap<PartKey, Resident>,
    layouts: Layouts,
    /// The draw group (group 2): the palette and the probe.
    draw: wgpu::BindGroupLayout,
    pipelines: HashMap<Built, wgpu::RenderPipeline>,
    module: Option<wgpu::ShaderModule>,
    defaults: Defaults,
    /// The SH layers a batch binds and never reads (the probe is the
    /// vertex stage's).
    unread: [wgpu::TextureView; 4],
    /// Each wrap sampler of `world::WRAP_CLAMPS`.
    wraps: Vec<wgpu::Sampler>,
    /// The material groups by shader tag, for the level of `generation`.
    generation: u64,
    groups: HashMap<map::TagId, wgpu::BindGroup>,
    maps: MapCache,
}

impl H3Objects {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX, ty, count: None };
        let draw = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("h3 object draw"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let zero = crate::gpu::texture(device, queue, &Image::solid([0; 4]), "h3 object unread sh");
        Self {
            device: device.clone(),
            parts: HashMap::new(),
            layouts: Layouts::new(device),
            draw,
            pipelines: HashMap::new(),
            module: None,
            defaults: Defaults::new(device, queue),
            unread: [zero.clone(), zero.clone(), zero.clone(), zero],
            wraps: world::WRAP_CLAMPS.iter().map(|&c| device.create_sampler(&world::wrap_sampler(c))).collect(),
            generation: 0,
            groups: HashMap::new(),
            maps: MapCache::new(),
        }
    }

    /// Whether these parts live on `device`.
    pub fn on(&self, device: &wgpu::Device) -> bool {
        self.device == *device
    }

    /// Uploads model `model`'s Halo 3 parts. Answers each part that did not
    /// upload, by name; those draw nothing.
    pub fn add_model(&mut self, queue: &wgpu::Queue, model: u32, parts: Vec<PartInput>) -> Vec<String> {
        let mut refused = Vec::new();
        for p in parts {
            let what = || format!("model {model:#x} section {} part {}: halo 3 {:?}", p.section, p.part, p.look.tag);
            if p.indices.is_empty() || p.vertices.is_empty() {
                refused.push(format!("{}: no triangles", what()));
                continue;
            }
            if let Some(&bad) = p.indices.iter().find(|&&i| i as usize >= p.vertices.len()) {
                refused.push(format!("{}: index {bad} past its {} vertices", what(), p.vertices.len()));
                continue;
            }
            if p.look.shader.family != Family::Standard {
                refused.push(format!("{}: the {} family draws the structure only", what(), p.look.shader.family.name()));
                continue;
            }
            let make = |label: &str, usage, bytes: &[u8]| {
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: bytes.len().max(4) as u64,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&buffer, 0, bytes);
                buffer
            };
            let part = Part {
                vertices: make("h3 object vertices", wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&p.vertices)),
                indices: make("h3 object indices", wgpu::BufferUsages::INDEX, bytemuck::cast_slice(&p.indices)),
                index_count: p.indices.len() as u32,
            };
            self.parts.insert((model, p.section, p.part), Resident { look: p.look, part });
        }
        refused
    }

    /// Drops model `model`'s parts (a reload or an edit).
    pub fn remove_model(&mut self, model: u32) {
        self.parts.retain(|&(m, _, _), _| m != model);
    }

    /// The look part `key` draws with, when resident.
    pub fn look(&self, key: PartKey) -> Option<&H3Look> {
        self.parts.get(&key).map(|r| &r.look)
    }

    /// How many parts are resident.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The family's object pipeline over these formats.
    fn pipeline(&mut self, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some(p) = self.pipelines.get(&(color, depth)) {
            return p.clone();
        }
        let device = &self.device;
        let module = self.module.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("h3 objects"),
                source: wgpu::ShaderSource::Wgsl(source().into()),
            })
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("h3 object layout"),
            bind_group_layouts: &[Some(&self.layouts.frame), Some(&self.layouts.batch), Some(&self.draw)],
            immediate_size: 0,
        });
        let attributes = vertex_attributes();
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("h3 object"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_object"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ObjectVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: color, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            // Two-sided and depth-written, as the family's world pipeline.
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert((color, depth), pipeline.clone());
        pipeline
    }

    /// The material group of `look` in `level`: its maps from the level's
    /// pack (each its family default where the pack lacks it, or there is
    /// no pack), lit by the vertex stage's probe.
    fn material(&mut self, queue: &wgpu::Queue, look: &H3Look, level: Option<&Level>) -> wgpu::BindGroup {
        let generation = level.map_or(0, |l| l.generation);
        if generation != self.generation {
            self.generation = generation;
            self.groups.clear();
            self.maps.clear();
        }
        if let Some(g) = self.groups.get(&look.tag) {
            return g.clone();
        }
        let pack = level.and_then(|l| l.pack.clone());
        let mut image = |key: u64| pack.as_deref().and_then(|p| world::pack_image(p, key));
        let group = world::batch_group(&self.device, queue, &self.layouts, &self.defaults, &look.shader, &self.unread, &mut self.maps, &mut image, |curves, bumps| {
            object_uniform(&look.shader, curves, bumps)
        });
        self.groups.insert(look.tag, group.clone());
        group
    }

    /// `draws` as commands on `color` and `depth` (of `formats`) under
    /// `view` and `camera`, in `level`: one render pass, the draws in the
    /// order given. A draw whose part is not resident is refused (logged
    /// once) and the rest draw.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        formats: (wgpu::TextureFormat, wgpu::TextureFormat),
        view: &ViewInputs,
        camera: Camera,
        level: Option<&Level>,
        draws: &[Draw],
    ) -> Encoded {
        let buffer = |device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages, bytes: &[u8]| {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (bytes.len() as u64).max(16),
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&b, 0, bytes);
            b
        };
        let frame_buffer = buffer(&self.device, "h3 object frame", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&crate::h1::world::frame_bytes(view)));
        let camera_buffer = buffer(&self.device, "h3 object camera", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&camera.bytes()));
        let eye_buffer = buffer(&self.device, "h3 object eye", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&world::eye_of(view)));
        let frame = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("h3 object frame"),
            layout: &self.layouts.frame,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.wraps[world::wrap_index()]) },
                wgpu::BindGroupEntry { binding: 2, resource: camera_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: eye_buffer.as_entire_binding() },
            ],
        });
        let pipeline = self.pipeline(formats.0, formats.1);
        let mut recorded = Vec::with_capacity(draws.len());
        for d in draws {
            let Some(resident) = self.parts.get(&d.key) else {
                logging::warn_once!(target: "native_render", "halo 3 object part {:?} is not resident: it draws nothing", d.key);
                continue;
            };
            let (look, part) = (resident.look.clone(), resident.part.clone());
            let material = self.material(queue, &look, level);
            let palette = buffer(&self.device, "h3 object palette", wgpu::BufferUsages::STORAGE, bytemuck::cast_slice(&d.palette));
            let probe = buffer(&self.device, "h3 object probe", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&d.probe));
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("h3 object draw"),
                layout: &self.draw,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: palette.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: probe.as_entire_binding() },
                ],
            });
            recorded.push(Recorded { material, group, part });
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
                    label: Some("h3 objects"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &color, depth_slice: None, resolve_target: None, ops: keep() })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth,
                        depth_ops: Some(keep()),
                        stencil_ops: stencil.then(keep),
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &frame, &[]);
                for r in &recorded {
                    pass.set_bind_group(1, &r.material, &[]);
                    pass.set_bind_group(2, &r.group, &[]);
                    pass.set_vertex_buffer(0, r.part.vertices.slice(..));
                    pass.set_index_buffer(r.part.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..r.part.index_count, 0, 0..1);
                }
            }),
        }
    }
}

/// The batch uniform of an object part: the world's ([`world::batch_uniform`])
/// with `params.y` 3: the vertex stage hands it the probe as a part lit per
/// vertex hands its texel, and the pixel lights it as `static_sh` does.
pub fn object_uniform(shader: &tags::h3_shader::Halo3Shader, curves: [[Curve; 2]; tags::h3_shader::LAYERS], bumps: [bool; tags::h3_shader::LAYERS]) -> [f32; world::BATCH_FLOATS] {
    let mut u = world::batch_uniform(shader, true, curves, bumps);
    u[5] = 3.0;
    u
}

/// The family's object WGSL: the world's ([`world::source`]) and the object
/// vertex stage.
pub fn source() -> String {
    format!("{}\n{}", world::source(Family::Standard), super::OBJECT)
}

struct Recorded {
    material: wgpu::BindGroup,
    group: wgpu::BindGroup,
    part: Part,
}

/// [`H3Objects::encode`]'s answer: how many draws it records, and the
/// commands that record them.
pub struct Encoded {
    pub draws: usize,
    pub commands: Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>,
}

/// A device's Halo 3 object parts, shared by the load that uploads them
/// and the stages that draw them.
pub type Shared = Arc<Mutex<Option<H3Objects>>>;

/// A view's Halo 3 object draws, after the objects' opaque pass or the
/// first person's layer 3.
pub struct ObjectStage {
    pub objects: Shared,
    pub draws: Vec<Draw>,
    /// The `render.toggle` pass the draws belong to.
    pub pass: crate::passes::Pass,
}

impl Stage for ObjectStage {
    fn name(&self) -> &'static str {
        "h3 objects"
    }

    fn pass(&self) -> Option<crate::passes::Pass> {
        Some(self.pass)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let nothing = || StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) });
        if !crate::passes::drawn(self.pass) || self.draws.is_empty() {
            return nothing();
        }
        if crate::program::drawing_multiview() {
            logging::warn_once!(target: "native_render", "halo 3 object parts are not drawn in a multiview pass yet");
            return nothing();
        }
        let mut guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        let Some(objects) = guard.as_mut().filter(|o| o.on(&t.device)) else {
            logging::warn_once!(target: "native_render", "halo 3 object parts are not resident on this device: they draw nothing");
            return nothing();
        };
        let level = level();
        let camera = world::current_camera().unwrap_or_else(|| Camera::of(level.as_ref().and_then(|l| l.bundle.as_deref())));
        let encoded = objects.encode(&t.queue, &t.color, &t.depth, (t.color_format, t.depth_format), view, camera, level.as_deref(), &self.draws);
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
    fn one_stored_weight_is_the_first_node_s_and_four_sum_to_one() {
        assert_eq!(weights(Attribute::Float(1), [0.25, 0.0, 0.0, 1.0]), [0.25, 0.75, 0.0, 0.0]);
        let w = weights(Attribute::PByte(4), [100.0 / 255.0, 100.0 / 255.0, 50.0 / 255.0, 6.0 / 255.0]);
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!((w[0] - 100.0 / 256.0).abs() < 1e-6);
    }

    #[test]
    fn byte_node_indices_are_stored_over_255() {
        assert_eq!(index(Attribute::PByte(4), 7.0 / 255.0), 7);
        assert_eq!(index(Attribute::Short(2), 7.0), 7);
    }

    #[test]
    fn a_frame_about_a_normal_is_orthonormal() {
        for n in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.6, 0.8]] {
            let (t, b) = frame_about(n);
            let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            assert!(dot(t, n).abs() < 1e-6 && dot(b, n).abs() < 1e-6 && dot(t, b).abs() < 1e-6);
            assert!((dot(t, t) - 1.0).abs() < 1e-5 && (dot(b, b) - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn an_object_batch_lights_its_vertex_stage_probe() {
        let s = tags::h3_shader::Halo3Shader::default();
        let u = object_uniform(&s, [[Curve::Gamma2; 2]; tags::h3_shader::LAYERS], [false; tags::h3_shader::LAYERS]);
        assert_eq!(u[5], 3.0);
    }

    /// The family's fragment stage with the object vertex stage parses and
    /// validates as one module.
    #[test]
    fn the_object_source_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(&source()).unwrap();
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap();
    }
}
