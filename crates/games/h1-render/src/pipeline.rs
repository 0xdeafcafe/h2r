//! The family's pipeline key and cache. A key is every pipeline-affecting
//! bit of a look; a look reaches its pipeline through [`PipelineCache`],
//! built once per key (docs/engine/native-render/h1-shaders.md, "Where
//! the family plugs in").

use std::collections::HashMap;

use super::blend::Blend;
use super::look::Family;
use native_render::pass_state::PassState;

/// What a pipeline is cached by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PipelineKey {
    pub family: Family,
    pub blend: Option<Blend>,
    pub depth_write: bool,
    pub depth_compare: wgpu::CompareFunction,
    pub cull: Option<wgpu::Face>,
    pub alpha_test: bool,
    /// Draws in the transparents (fog mixed in the program).
    pub transparent: bool,
}

impl PipelineKey {
    pub fn new(family: Family, state: &PassState, blend: Option<Blend>, transparent: bool) -> Self {
        Self {
            family,
            blend,
            depth_write: state.depth_write,
            depth_compare: state.depth_compare,
            cull: state.primitive.cull_mode,
            alpha_test: state.alpha_test.is_some(),
            transparent,
        }
    }
}

/// A cache of built pipelines by key.
pub struct PipelineCache<P> {
    built: HashMap<PipelineKey, P>,
    builds: usize,
}

impl<P> Default for PipelineCache<P> {
    fn default() -> Self {
        Self { built: HashMap::new(), builds: 0 }
    }
}

impl<P> PipelineCache<P> {
    /// The pipeline for `key`, built by `build` the first time.
    pub fn get_or_build(&mut self, key: PipelineKey, build: impl FnOnce(&PipelineKey) -> P) -> &P {
        if !self.built.contains_key(&key) {
            self.builds += 1;
            let p = build(&key);
            self.built.insert(key, p);
        }
        &self.built[&key]
    }

    /// How many pipelines were built.
    pub fn builds(&self) -> usize {
        self.builds
    }

    pub fn len(&self) -> usize {
        self.built.len()
    }

    pub fn is_empty(&self) -> bool {
        self.built.is_empty()
    }
}

/// The two bind group layouts every family program of the foundation reads:
/// group 0 the frame uniform, group 1 the batch (uniform, base map,
/// lightmap, sampler).
pub struct Layouts {
    pub frame: wgpu::BindGroupLayout,
    pub batch: wgpu::BindGroupLayout,
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Self {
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
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let frame = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("h1 frame"),
            entries: &[uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let batch = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("h1 batch"),
            entries: &[
                uniform(0, wgpu::ShaderStages::FRAGMENT),
                texture(1),
                texture(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        Self { frame, batch }
    }
}

/// The vertex attributes of [`native_render::world::WorldVertex`] the family
/// reads: position, base UV, lightmap UV and the packed normal word.
pub fn vertex_attributes() -> [wgpu::VertexAttribute; 4] {
    use native_render::world::WorldVertex as W;
    [
        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: std::mem::offset_of!(W, position) as u64, shader_location: 0 },
        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: std::mem::offset_of!(W, uv) as u64, shader_location: 1 },
        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: std::mem::offset_of!(W, lightmap_uv) as u64, shader_location: 2 },
        wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: std::mem::offset_of!(W, packed) as u64, shader_location: 3 },
    ]
}

/// Builds the pipeline of `key` over the structure's vertices.
pub fn build(
    device: &wgpu::Device,
    layouts: &Layouts,
    key: &PipelineKey,
    color: wgpu::TextureFormat,
    depth: Option<wgpu::TextureFormat>,
) -> wgpu::RenderPipeline {
    build_with(device, layouts, key, color, depth, &wgpu::StencilState::default())
}

/// The primitive, depth and colour state a pipeline of `key` is made
/// with: [`build_with`]'s, and what its world packets report
/// ([`described`]).
fn states(
    key: &PipelineKey,
    color: wgpu::TextureFormat,
    depth: Option<wgpu::TextureFormat>,
    stencil: &wgpu::StencilState,
) -> (wgpu::PrimitiveState, Option<wgpu::DepthStencilState>, wgpu::ColorTargetState) {
    (
        wgpu::PrimitiveState { cull_mode: key.cull, ..Default::default() },
        depth.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(key.depth_write),
            depth_compare: Some(key.depth_compare),
            stencil: stencil.clone(),
            bias: Default::default(),
        }),
        wgpu::ColorTargetState { format: color, blend: key.blend.map(super::blend::state), write_mask: wgpu::ColorWrites::ALL },
    )
}

/// The state a world packet drawing a pipeline of `key` reports to the
/// pass it joins (`GpuWorld::culled_selection_draws`).
pub fn described(
    key: &PipelineKey,
    color: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    stencil: &wgpu::StencilState,
) -> gfx::pipeline::PipelineKey {
    let (primitive, depth_stencil, color_target) = states(key, color, Some(depth), stencil);
    gfx::pipeline::PipelineKey {
        shader: native_render::program::WORLD_FAMILY_PROGRAM,
        vertex_buffers: Vec::new(),
        primitive,
        depth_stencil,
        color_target,
        samples: 1,
        multiview: false,
    }
}

/// [`build`] with the stencil state the world pass draws with.
pub fn build_with(
    device: &wgpu::Device,
    layouts: &Layouts,
    key: &PipelineKey,
    color: wgpu::TextureFormat,
    depth: Option<wgpu::TextureFormat>,
    stencil: &wgpu::StencilState,
) -> wgpu::RenderPipeline {
    let source = match key.family {
        Family::Placeholder => super::source(super::PLACEHOLDER),
        // A plasma draws on object parts (`super::plasma::Pipelines`); this
        // builder makes the structure's pipelines.
        Family::Plasma => {
            logging::warn_once!(target: "native_render", "halo 1 spla on structure geometry draws as the placeholder; the plasma draws on objects");
            super::source(super::PLACEHOLDER)
        }
    };
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("h1 placeholder"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("h1 layout"),
        bind_group_layouts: &[Some(&layouts.frame), Some(&layouts.batch)],
        immediate_size: 0,
    });
    let attributes = vertex_attributes();
    let (primitive, depth_stencil, target) = states(key, color, depth, stencil);
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("h1 pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<native_render::world::WorldVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(target)],
        }),
        primitive,
        depth_stencil,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}
