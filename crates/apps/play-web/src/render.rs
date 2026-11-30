//! The scene on the GPU (docs/apps/play-web/web-scene.md, "How it works"): one
//! vertex and index buffer, a texture per base map and lightmap page, a
//! bind group per pair, and two pipelines, opaque then blended. The same
//! code draws to the browser's canvas through WebGPU and to a texture in
//! the host tests.
//!
//! The shading is the lightmap layer's in gamma space, as the Xbox's D3D
//! draws it without sRGB: base map times lightmap page, doubled
//! (`scenario-edit/src/render.rs`, `LIGHTMAP_SCALE`). Textures are uploaded
//! `Rgba8Unorm` and the target is a plain (not sRGB) format.

use wgpu::util::DeviceExt;

use crate::camera::Mat4;
use crate::scene::{Scene, Vertex};

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// What the scene is drawn over until the sky is: a dark blue-black.
pub const CLEAR: wgpu::Color = wgpu::Color { r: 0.012, g: 0.016, b: 0.03, a: 1.0 };

const SHADER: &str = r#"
struct U { view_proj: mat4x4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(1) @binding(0) var base_map: texture_2d<f32>;
@group(1) @binding(1) var lightmap: texture_2d<f32>;
@group(1) @binding(2) var wrapped: sampler;
@group(1) @binding(3) var edged: sampler;

struct V {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) luv: vec2<f32>,
};

@vertex fn vs(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) luv: vec2<f32>) -> V {
    var o: V;
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.uv = uv;
    o.luv = luv;
    return o;
}

// The base map times the lightmap page, doubled, in gamma space.
fn shade(v: V) -> vec4<f32> {
    let c = textureSample(base_map, wrapped, v.uv);
    let l = textureSample(lightmap, edged, v.luv).rgb;
    return vec4<f32>(min(c.rgb * l * 2.0, vec3<f32>(1.0)), c.a);
}

@fragment fn fs_opaque(v: V) -> @location(0) vec4<f32> {
    return vec4<f32>(shade(v).rgb, 1.0);
}

@fragment fn fs_blend(v: V) -> @location(0) vec4<f32> {
    return shade(v);
}
"#;

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x2];

struct GpuDraw {
    indices: std::ops::Range<u32>,
    bind: usize,
    transparent: bool,
}

/// The uploaded scene and what draws it.
pub struct Renderer {
    opaque: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    globals: wgpu::BindGroup,
    binds: Vec<wgpu::BindGroup>,
    draws: Vec<GpuDraw>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    depth: Option<([u32; 2], wgpu::TextureView)>,
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, t: &crate::scene::Texture, max: u32) -> wgpu::TextureView {
    // Levels over the device's limit are left out, as the load leaves out
    // those over `MAX_TEXTURE`.
    let fits = |l: usize| (t.width >> l).max(1) <= max && (t.height >> l).max(1) <= max;
    let skip = (0..t.levels.len()).find(|&l| fits(l)).unwrap_or(t.levels.len() - 1);
    let levels = &t.levels[skip..];
    let (width, height) = ((t.width >> skip).max(1), (t.height >> skip).max(1));
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("play-web texture"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, rgba) in levels.iter().enumerate() {
        let (w, h) = ((width >> level).max(1), (height >> level).max(1));
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }
    texture.create_view(&Default::default())
}

impl Renderer {
    /// Uploads `scene` for drawing to a `format` target. The scene's
    /// textures are dropped once uploaded.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, scene: Scene) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("play-web scene"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("play-web globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("play-web material"),
            entries: &[texture_entry(0), texture_entry(1), sampler_entry(2), sampler_entry(3)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("play-web scene"),
            bind_group_layouts: &[Some(&globals_layout), Some(&material_layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str, blend: Option<wgpu::BlendState>, write: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("play-web scene"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &VERTEX_ATTRIBUTES,
                    })],
                },
                // Both sides: the orbit may see a surface from behind.
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let opaque = pipeline("fs_opaque", None, true);
        let blend = pipeline("fs_blend", Some(wgpu::BlendState::ALPHA_BLENDING), false);

        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("play-web view"),
            size: std::mem::size_of::<Mat4>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("play-web globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        let sampler = |mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("play-web"),
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        let (wrapped, edged) = (sampler(wgpu::AddressMode::Repeat), sampler(wgpu::AddressMode::ClampToEdge));

        let max = device.limits().max_texture_dimension_2d;
        let views: Vec<wgpu::TextureView> = scene.textures.iter().map(|t| upload(device, queue, t, max)).collect();
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        let mut binds = Vec::new();
        let draws = scene
            .draws
            .iter()
            .map(|d| {
                let bind = match pairs.iter().position(|&p| p == (d.base_map, d.lightmap)) {
                    Some(i) => i,
                    None => {
                        let view = |t: u32| &views[(t as usize).min(views.len() - 1)];
                        binds.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("play-web material"),
                            layout: &material_layout,
                            entries: &[
                                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view(d.base_map)) },
                                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view(d.lightmap)) },
                                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&wrapped) },
                                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&edged) },
                            ],
                        }));
                        pairs.push((d.base_map, d.lightmap));
                        pairs.len() - 1
                    }
                };
                GpuDraw { indices: d.first..d.first + d.count, bind, transparent: d.transparent }
            })
            .collect();
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("play-web vertices"),
            contents: bytemuck::cast_slice(&scene.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("play-web indices"),
            contents: bytemuck::cast_slice(&scene.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self { opaque, blend, uniforms, globals, binds, draws, vertices, indices, depth: None }
    }

    /// Draws the scene seen through `view_proj` into `target`, `size`
    /// pixels, and submits it.
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, target: &wgpu::TextureView, size: [u32; 2], view_proj: &Mat4) {
        if self.depth.as_ref().is_none_or(|(s, _)| *s != size) {
            let depth = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("play-web depth"),
                size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.depth = Some((size, depth.create_view(&Default::default())));
        }
        let Some((_, depth)) = self.depth.as_ref() else {
            return;
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(view_proj));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("play-web frame") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("play-web scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(CLEAR), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            for transparent in [false, true] {
                pass.set_pipeline(if transparent { &self.blend } else { &self.opaque });
                for d in self.draws.iter().filter(|d| d.transparent == transparent) {
                    pass.set_bind_group(1, &self.binds[d.bind], &[]);
                    pass.draw_indexed(d.indices.clone(), 0, 0..1);
                }
            }
        }
        queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests;
