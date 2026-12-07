//! `spla`, transparent plasma, on an object part
//! (docs/engine/native-render/h1-shaders.md, "`spla`, plasma"): the look
//! of an `spla` tag, the two volume maps, the per-draw constants the
//! executable's routine stores, and the pipeline that draws a part through
//! `plasma.wgsl`.
//!
//! The pixel maths is `reference/plasma.rs`; the WGSL is checked against it
//! (`tests/h1_plasma.rs`). Missing pieces log once and draw nothing, never
//! panic.

use std::collections::HashMap;

use h1_contract::shaders::plasma::{Params, Plasma};
use map::TagId;
use tags::material::H1Group;

use super::blend::{self, Blend, FadeMode};
use super::look::{Family, H1Look, Origin, Role, Uniforms};
use super::object::{self, ObjectVertex, Part};
use super::pipeline::{self, PipelineKey};
use super::reference::plasma::{self as reference, Constants};
use native_render::pass_state::PassState;

/// The program's WGSL, with the shared pieces ahead of it.
pub fn source() -> String {
    super::source(include_str!("plasma.wgsl"))
}

/// Plasma adds its colour times its alpha (**E** blend source factor
/// `0x302`, destination `1`, add: `0x6d65b` to `0x6d6a1`).
pub const BLEND: Blend = Blend::AlphaMultiplyAdd;

/// The look of the `spla` tag `tag` whose root bytes are `root` (the map's;
/// `h1_contract::shaders::plasma`). `None` when the root does not read,
/// logged once. The slot and sort entry follow the group's table; the
/// state is Halo 1's: depth read and never written, two-sided, the plasma
/// blend, no alpha test (**E** `0x6d62d` to `0x6d6d5`).
pub fn look(tag: TagId, origin: Origin, before_water: bool, root: &[u8]) -> Option<H1Look> {
    let plasma = match Plasma::read(root) {
        Ok(p) => p,
        Err(why) => {
            logging::warn_once!(target: "native_render", "halo 1 spla {tag:?}: {why}; the plasma is not drawn");
            return None;
        }
    };
    let mut look = super::look::look(H1Group::Spla, tag, origin, before_water);
    look.family = Family::Plasma;
    look.blend = Some(BLEND);
    look.fade = FadeMode::None;
    look.state = PassState {
        blend: Some(blend::state(BLEND)),
        color_writes: wgpu::ColorWrites::ALL,
        ..look.state
    };
    look.bitmaps = [(Role::NoiseA, plasma.map), (Role::NoiseB, plasma.second_map)]
        .into_iter()
        .filter_map(|(role, r)| Some((role, TagId(r?.id))))
        .collect();
    look.uniforms = Uniforms::default();
    look.plasma = Some(plasma.params);
    look.key = PipelineKey::new(Family::Plasma, &look.state, look.blend, true);
    Some(look)
}

/// The look of a plasma whose tag is not at hand: the numbers all zero, no
/// noise map. What a host that only describes the group (Studio's
/// `shader.preview`, `view.stats`) asks for.
pub fn blank_look(tag: TagId, origin: Origin, before_water: bool) -> H1Look {
    use h1_contract::shaders::plasma::{MAP, ROOT_LEN, SECOND_MAP};
    let mut root = vec![0u8; ROOT_LEN];
    for at in [MAP, SECOND_MAP] {
        root[at..at + 4].copy_from_slice(&u32::from_be_bytes(*b"bitm").to_le_bytes());
        root[at + 12..at + 16].copy_from_slice(&u32::MAX.to_le_bytes());
    }
    look(tag, origin, before_water, &root).expect("a root of null references reads")
}

/// What an object gives one plasma draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Inputs<'a> {
    /// The object's functions and change colours; `None` for a model with
    /// no object (a preview).
    pub object: Option<reference::Object>,
    /// The animation time in seconds.
    pub time: f32,
    /// The eye in world space.
    pub eye: [f32; 3],
    /// The part's palette: three rows per node.
    pub palette: &'a [[f32; 4]],
}

/// The draw block `plasma.wgsl`'s `Draw` reads, 144 bytes.
pub fn draw_bytes(params: &Params, inputs: &Inputs<'_>) -> [f32; 36] {
    let c: Constants = reference::constants(params, inputs.object.as_ref(), inputs.time);
    let mut out = [0.0; 36];
    out[0..4].copy_from_slice(&c.colour_diff);
    out[4..8].copy_from_slice(&c.colour_base);
    for (k, row) in c.texgen.iter().enumerate() {
        out[8 + 4 * k..12 + 4 * k].copy_from_slice(row);
    }
    out[32..35].copy_from_slice(&inputs.eye);
    out[35] = c.offset;
    out
}

/// The bind group layouts of the plasma program: group 0 is the family's
/// view block, 1 the material (two volumes and their sampler), 2 the draw
/// (the constants and the palette).
pub struct Layouts {
    pub frame: wgpu::BindGroupLayout,
    pub material: wgpu::BindGroupLayout,
    pub draw: wgpu::BindGroupLayout,
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Self {
        let volume = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D3,
                multisampled: false,
            },
            count: None,
        };
        let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        Self {
            frame: pipeline::Layouts::new(device).frame,
            material: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("h1 plasma material"),
                entries: &[
                    volume(0),
                    volume(1),
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            }),
            draw: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("h1 plasma draw"),
                entries: &[
                    buffer(0, wgpu::BufferBindingType::Uniform),
                    buffer(1, wgpu::BufferBindingType::Storage { read_only: true }),
                ],
            }),
        }
    }
}

/// The sampler the noise volumes take: wrapped on every axis, linear
/// (**E** the stage states `0x6d55c` to `0x6d62d`: address modes 1, filters 2).
pub fn sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("h1 plasma sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    })
}

/// A plasma material's bind group over its two noise volumes.
pub fn material_group(
    device: &wgpu::Device,
    layouts: &Layouts,
    a: &wgpu::TextureView,
    b: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("h1 plasma material"),
        layout: &layouts.material,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

/// One draw's bind group: its constants and palette.
pub fn draw_group(device: &wgpu::Device, queue: &wgpu::Queue, layouts: &Layouts, params: &Params, inputs: &Inputs<'_>) -> wgpu::BindGroup {
    let make = |label: &str, usage, bytes: &[u8]| {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes.len().max(16) as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, bytes);
        buffer
    };
    let uniform = make("h1 plasma draw", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&draw_bytes(params, inputs)));
    let palette = make("h1 plasma palette", wgpu::BufferUsages::STORAGE, bytemuck::cast_slice(inputs.palette));
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("h1 plasma draw"),
        layout: &layouts.draw,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: palette.as_entire_binding() },
        ],
    })
}

type Built = (PipelineKey, wgpu::TextureFormat, wgpu::TextureFormat);

/// The plasma pipelines of a set of looks, made once per key and target
/// formats.
pub struct Pipelines {
    pub layouts: Layouts,
    module: Option<wgpu::ShaderModule>,
    built: HashMap<Built, wgpu::RenderPipeline>,
}

impl Pipelines {
    pub fn new(device: &wgpu::Device) -> Self {
        Self { layouts: Layouts::new(device), module: None, built: HashMap::new() }
    }

    /// The pipeline of `look` over `color` and `depth` targets. `None` for a
    /// look that is not a plasma's.
    pub fn get(&mut self, device: &wgpu::Device, look: &H1Look, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> Option<&wgpu::RenderPipeline> {
        if look.family != Family::Plasma {
            return None;
        }
        let built = (look.key, color, depth);
        if !self.built.contains_key(&built) {
            let module = self.module.get_or_insert_with(|| {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("h1 plasma"),
                    source: wgpu::ShaderSource::Wgsl(source().into()),
                })
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("h1 plasma layout"),
                bind_group_layouts: &[Some(&self.layouts.frame), Some(&self.layouts.material), Some(&self.layouts.draw)],
                immediate_size: 0,
            });
            let attributes = object::vertex_attributes();
            let key = &look.key;
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("h1 plasma"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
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
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color,
                        blend: key.blend.map(blend::state),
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
            self.built.insert(built, pipeline);
        }
        self.built.get(&built)
    }
}

/// Records one part's draw: the family's view block, the material and the
/// draw groups, the part's buffers.
pub fn record<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    pipeline: &'a wgpu::RenderPipeline,
    frame: &'a wgpu::BindGroup,
    material: &'a wgpu::BindGroup,
    draw: &'a wgpu::BindGroup,
    part: &'a Part,
) {
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, frame, &[]);
    pass.set_bind_group(1, material, &[]);
    pass.set_bind_group(2, draw, &[]);
    pass.set_vertex_buffer(0, part.vertices.slice(..));
    pass.set_index_buffer(part.indices.slice(..), wgpu::IndexFormat::Uint32);
    pass.draw_indexed(0..part.index_count, 0, 0..1);
}
