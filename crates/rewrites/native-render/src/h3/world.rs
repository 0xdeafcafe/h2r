//! The Halo 3 family's binding to the world pass: a level's stored Halo 3
//! shaders as [`H3World`], held by `program::ProgramSet` beside the
//! translated programs and the Halo 1 looks (docs/tools/h3/materials.md,
//! "In the world pass"). A batch of a Halo 3 material takes the family's
//! pipeline, the view block at group 0 (Halo 1's, `h1/view.wgsl`) and its
//! own group at 1: the uniform, the base, detail and bump maps, the four
//! SH layers of its bundle page and two samplers.
//!
//! A material names its chart ([`tags::h3_shader::Halo3Shader::page`]): a
//! page of the BSP's Halo 3 lightmap bundle, or none. A part with none (an
//! instance Halo 3 lights per vertex, a loss until the per-vertex decode)
//! reads one texel, the mean of the bundle's lit texels. With no bundle
//! every part reads that texel as white light, logged once.

use std::collections::HashMap;

use content::lightmap_bundle::{Bundle, ShLevel, f16_pack, f16_unpack};
use content::texture_pack::Curve;
use tags::h3_shader::{Family, Halo3Shader, Map};

use crate::gpu::{Image, texture};
use crate::program::ViewInputs;
use crate::world::World;

/// The exposure of a level with no Halo 3 light ([`auto_exposure`]);
/// `g_exposure.x` of `static_per_pixel` multiplies the lit colour.
pub const EXPOSURE: f32 = 1.0;

/// The exposure a level is drawn with: Halo 3 sets `g_exposure` each
/// frame from the camera's auto exposure, whose settings are not read.
/// This stands for it with one value a level (**S**): the one that draws
/// an albedo under the bundle's mean light at that albedo, `pi / Y` with
/// `Y` the luminance of the mean lit texel's irradiance averaged over the
/// six axis normals. [`EXPOSURE`] with no bundle or no light.
pub fn auto_exposure(bundle: Option<&Bundle>) -> f32 {
    let Some(b) = bundle else { return EXPOSURE };
    let levels: Vec<&ShLevel> = b.sh_pages.iter().filter_map(|p| p.mips.first()).collect();
    let m = mean_texel(&levels);
    let sample = content::lightmap_bundle::Sample::Halo3 { sh: m.map(|v| [v[0], v[1], v[2]]), dominant: [m[0][3], m[1][3], m[2][3]] };
    let axes = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
    let y = axes
        .iter()
        .map(|&n| {
            let e = sample.irradiance(n, &[]);
            0.2126 * e[0] + 0.7152 * e[1] + 0.0722 * e[2]
        })
        .sum::<f32>()
        / 6.0;
    if y.is_finite() && y > 1e-6 { std::f32::consts::PI / y } else { EXPOSURE }
}

/// One stored Halo 3 material of the level.
#[derive(Clone, Debug, PartialEq)]
pub struct H3Look {
    pub tag: map::TagId,
    pub shader: Halo3Shader,
}

/// The four SH layers of one page, made textures.
#[derive(Clone)]
struct Page {
    layers: [wgpu::TextureView; 4],
}

/// One texel a layer: the mean of `level`'s texels whose coefficients are
/// not all zero (the lit ones).
pub fn mean_texel(levels: &[&ShLevel]) -> [[f32; 4]; 4] {
    let mut sum = [[0.0f64; 4]; 4];
    let mut n = 0usize;
    for l in levels {
        for i in 0..l.sh[0].len() {
            if (0..4).all(|k| l.sh[k][i][..3].iter().all(|&h| h == 0)) {
                continue;
            }
            n += 1;
            for k in 0..4 {
                for c in 0..4 {
                    sum[k][c] += f64::from(f16_unpack(l.sh[k][i][c]));
                }
            }
        }
    }
    if n == 0 {
        // No lit texel: white light from every side (L00 alone).
        return [[1.0 / 0.886_227, 1.0 / 0.886_227, 1.0 / 0.886_227, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
    }
    sum.map(|k| k.map(|v| (v / n as f64) as f32))
}

fn sh_texture(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, texels: &[[u16; 4]], label: &str) -> wgpu::TextureView {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        bytemuck::cast_slice(texels),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(8 * width), rows_per_image: Some(height) },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    t.create_view(&Default::default())
}

/// The per-batch uniform block (`standard.wgsl`'s `Batch`): 6 vectors.
/// `curves` are the base and detail maps' ([`Curve`] as 0, 1, 2).
pub fn batch_uniform(shader: &Halo3Shader, lit: bool, exposure: f32, curves: [Curve; 2]) -> [f32; BATCH_FLOATS] {
    let mut u = [0.0f32; BATCH_FLOATS];
    u[0..4].copy_from_slice(&shader.albedo_color);
    for (k, t) in shader.transforms.iter().enumerate() {
        u[4 + 4 * k..8 + 4 * k].copy_from_slice(t);
    }
    u[16] = shader.diffuse_coefficient;
    u[17] = exposure;
    u[18] = f32::from(u8::from(shader.bump && shader.maps[Map::Bump as usize].is_some()));
    u[19] = f32::from(u8::from(lit));
    u[20] = f32::from(curves[0] as u8);
    u[21] = f32::from(curves[1] as u8);
    u
}

/// The floats of the per-batch uniform block.
pub const BATCH_FLOATS: usize = 24;

/// The two bind group layouts: group 0 the view block, group 1 the batch.
pub struct Layouts {
    pub frame: wgpu::BindGroupLayout,
    pub batch: wgpu::BindGroupLayout,
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Self {
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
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
        let sampler = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let frame = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("h3 frame"),
            entries: &[uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let mut entries = vec![uniform(0, wgpu::ShaderStages::FRAGMENT)];
        entries.extend((1..8).map(texture));
        entries.extend([sampler(8), sampler(9)]);
        let batch = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("h3 batch"), entries: &entries });
        Self { frame, batch }
    }
}

/// The family's WGSL: Halo 1's common pieces and view block, the lightmap
/// evaluator, then the family's body.
pub fn source(family: Family) -> String {
    let body = match family {
        Family::Standard => super::STANDARD,
    };
    format!("{}\n{}\n{}\n{body}", crate::h1::COMMON, crate::h1::VIEW, shaders::psh::LIGHTMAP_WGSL)
}

/// The vertex attributes of [`crate::world::WorldVertex`] the family reads:
/// position, base UV, lightmap UV, normal, binormal, tangent.
pub fn vertex_attributes() -> [wgpu::VertexAttribute; 6] {
    use crate::world::WorldVertex as W;
    let at = |format, offset: usize, shader_location| wgpu::VertexAttribute { format, offset: offset as u64, shader_location };
    [
        at(wgpu::VertexFormat::Float32x3, std::mem::offset_of!(W, position), 0),
        at(wgpu::VertexFormat::Float32x2, std::mem::offset_of!(W, uv), 1),
        at(wgpu::VertexFormat::Float32x2, std::mem::offset_of!(W, lightmap_uv), 2),
        at(wgpu::VertexFormat::Float32x3, std::mem::offset_of!(W, normal), 3),
        at(wgpu::VertexFormat::Float32x3, std::mem::offset_of!(W, binormal), 4),
        at(wgpu::VertexFormat::Float32x3, std::mem::offset_of!(W, tangent), 5),
    ]
}

/// The opaque pipeline of `family` over the structure's vertices: depth
/// written, back faces culled (Halo 3's opaque default, **S**).
pub fn pipeline(
    device: &wgpu::Device,
    layouts: &Layouts,
    family: Family,
    color: wgpu::TextureFormat,
    depth: Option<wgpu::TextureFormat>,
    stencil: &wgpu::StencilState,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("h3 standard"),
        source: wgpu::ShaderSource::Wgsl(source(family).into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("h3 layout"),
        bind_group_layouts: &[Some(&layouts.frame), Some(&layouts.batch)],
        immediate_size: 0,
    });
    let attributes = vertex_attributes();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("h3 pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<crate::world::WorldVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: color, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        // Two-sided until the winding Halo 3's opaque state culls is read
        // (the converter fixes winding per mesh, `fix_winding`).
        primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
        depth_stencil: depth.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: stencil.clone(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

type Built = (Family, wgpu::TextureFormat, wgpu::TextureFormat, wgpu::StencilState);

/// A level's Halo 3 materials, bound.
pub struct H3World {
    looks: HashMap<u16, H3Look>,
    layouts: Layouts,
    frame: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    groups: Vec<Option<wgpu::BindGroup>>,
    pipelines: HashMap<Built, wgpu::RenderPipeline>,
}

impl H3World {
    /// Binds `looks` (by material) over `world`'s batches. `map_image`
    /// gives a map by its key ([`Halo3Shader::maps`]) with the curve its
    /// fetch reads it through, from the BSP's texture pack; `bundle` is
    /// the BSP's Halo 3 lightmap bundle. `None` when no batch names one of
    /// the looks.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        looks: HashMap<u16, H3Look>,
        map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>,
        bundle: Option<&Bundle>,
        exposure: f32,
    ) -> Option<Self> {
        if !world.batches.iter().any(|b| looks.contains_key(&b.material)) {
            return None;
        }
        if bundle.is_none() {
            logging::warn_once!(target: "native_render", "halo 3 materials have no lightmap bundle: they draw in white light");
        }
        let layouts = Layouts::new(device);
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("h3 frame"),
            size: (crate::h1::world::FRAME_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("h3 frame"),
            layout: &layouts.frame,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() }],
        });
        let wrap = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("h3 wrap"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let clamped = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("h3 lightmap"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // Defaults a map the material does not name reads: white base and
        // detail at the neutral grey, a flat bump.
        let white = texture(device, queue, &Image::solid([255; 4]), "h3 white");
        let grey = texture(device, queue, &Image::solid([128, 128, 128, 255]), "h3 detail grey");
        let flat = texture(device, queue, &Image::solid([128, 128, 255, 255]), "h3 flat bump");
        let mean = {
            let levels: Vec<&ShLevel> = bundle.iter().flat_map(|b| b.sh_pages.iter().filter_map(|p| p.mips.first())).collect();
            let m = mean_texel(&levels);
            let layer = |k: usize| sh_texture(device, queue, 1, 1, &[m[k].map(f16_pack)], "h3 mean light");
            Page { layers: [layer(0), layer(1), layer(2), layer(3)] }
        };
        let mut pages: HashMap<u32, Page> = HashMap::new();
        let mut maps: HashMap<u64, Option<(wgpu::TextureView, Curve)>> = HashMap::new();
        let mut groups = Vec::with_capacity(world.batches.len());
        for b in &world.batches {
            let Some(look) = looks.get(&b.material) else {
                groups.push(None);
                continue;
            };
            let s = &look.shader;
            let page = s.page.and_then(|p| {
                if !pages.contains_key(&p) {
                    let sp = bundle?.sh_pages.iter().find(|q| q.index == p)?;
                    let l = sp.mips.first()?;
                    let layer = |k: usize| sh_texture(device, queue, sp.width, sp.height, &l.sh[k], "h3 sh page");
                    pages.insert(p, Page { layers: [layer(0), layer(1), layer(2), layer(3)] });
                }
                pages.get(&p).cloned()
            });
            let lit = page.is_some();
            let page = page.unwrap_or_else(|| mean.clone());
            // A map the pack lacks reads the default, which is stored
            // linear-to-gamma-2 like the maps it stands for.
            let mut view = |m: Map, default: &wgpu::TextureView| {
                s.maps[m as usize]
                    .and_then(|key| {
                        maps.entry(key)
                            .or_insert_with(|| map_image(key).map(|(image, curve)| (texture(device, queue, &image, "h3 map"), curve)))
                            .clone()
                    })
                    .unwrap_or_else(|| (default.clone(), Curve::Gamma2))
            };
            let ((base, base_curve), (detail, detail_curve), (bump, _)) = (view(Map::Base, &white), view(Map::Detail, &grey), view(Map::Bump, &flat));
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("h3 batch"),
                size: (BATCH_FLOATS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&uniform, 0, bytemuck::cast_slice(&batch_uniform(s, lit, exposure, [base_curve, detail_curve])));
            let tv = wgpu::BindingResource::TextureView;
            groups.push(Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("h3 batch"),
                layout: &layouts.batch,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: tv(&base) },
                    wgpu::BindGroupEntry { binding: 2, resource: tv(&detail) },
                    wgpu::BindGroupEntry { binding: 3, resource: tv(&bump) },
                    wgpu::BindGroupEntry { binding: 4, resource: tv(&page.layers[0]) },
                    wgpu::BindGroupEntry { binding: 5, resource: tv(&page.layers[1]) },
                    wgpu::BindGroupEntry { binding: 6, resource: tv(&page.layers[2]) },
                    wgpu::BindGroupEntry { binding: 7, resource: tv(&page.layers[3]) },
                    wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::Sampler(&wrap) },
                    wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::Sampler(&clamped) },
                ],
            })));
        }
        Some(Self { looks, layouts, frame, frame_group, groups, pipelines: HashMap::new() })
    }

    /// Whether `material` draws as a Halo 3 look.
    pub fn has(&self, material: u16) -> bool {
        self.looks.contains_key(&material)
    }

    /// Whether batch `index` has its group.
    pub fn has_batch(&self, index: usize) -> bool {
        self.groups.get(index).is_some_and(Option::is_some)
    }

    /// The look of `material`.
    pub fn look(&self, material: u16) -> Option<&H3Look> {
        self.looks.get(&material)
    }

    /// Makes the pipelines of every family for these formats and stencil
    /// state, once each. A multiview pass makes none.
    pub fn pipelines(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> bool {
        if crate::program::drawing_multiview() {
            logging::warn_once!(target: "native_render", "halo 3 parts are not drawn in a multiview pass yet");
            return false;
        }
        for look in self.looks.values() {
            let built = (look.shader.family, color, depth, stencil.clone());
            self.pipelines
                .entry(built)
                .or_insert_with(|| pipeline(device, &self.layouts, look.shader.family, color, Some(depth), stencil));
        }
        true
    }

    /// Batch `index`'s pipeline, view group and own group, when the
    /// pipelines for these formats are made.
    pub fn batch(
        &self,
        index: usize,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, &wgpu::BindGroup)> {
        let family = self.looks.get(&material)?.shader.family;
        let pipeline = self.pipelines.get(&(family, color, depth, stencil.clone()))?;
        Some((pipeline, &self.frame_group, self.groups.get(index)?.as_ref()?))
    }

    /// The view block's buffer, offset and bytes for `view` (Halo 1's
    /// layout, [`crate::h1::world::frame_bytes`]).
    pub fn frame_write(&self, view: &ViewInputs) -> (wgpu::Buffer, u64, Vec<u8>) {
        (self.frame.clone(), 0, bytemuck::cast_slice(&crate::h1::world::frame_bytes(view)).to_vec())
    }
}
