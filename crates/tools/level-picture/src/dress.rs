//! What a map wears over the level's own picture
//! (docs/apps/studio/water-and-sky.md, "What the game draws"): the sky, fog
//! and water of the documents Studio edits, before a build puts them in the
//! map.
//!
//! ```text
//!  worlds, objects ─> fog, by the depth ─> sky, where nothing stands ─> water
//! ```
//!
//! The water is this module's own: the game's water stage reads the game's
//! memory. It stands still, and mirrors the sky alone.

use std::sync::Arc;

use frame_types::RenderCamera;
use level_frame::{Attached, LevelLayer};
use native_render::program::ViewInputs;
use serde::{Deserialize, Serialize};

/// The most corners all of its water has together.
pub const MAX_CORNERS: usize = 1 << 20;
/// The widest a sky's picture is.
pub const MAX_WIDTH: u32 = 8192;

/// A sky as one picture: north in its middle column, west to the left of it,
/// straight up at the top.
#[derive(Clone, PartialEq)]
pub struct Dome {
    pub width: u32,
    pub height: u32,
    /// Display levels, four bytes a pixel.
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Dome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Dome {}x{}", self.width, self.height)
    }
}

/// The one fog a view has, by view depth.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Haze {
    /// Display levels.
    pub colour: [f32; 3],
    /// World units from the eye.
    pub starts: f32,
    pub full: f32,
    /// How much it hides at the most, 0 to 1; 0 is clear air.
    pub thickest: f32,
}

impl Haze {
    pub const CLEAR: Haze = Haze { colour: [0.0; 3], starts: 0.0, full: 1.0, thickest: 0.0 };
}

/// One body of water.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pool {
    /// The light it gives back, in linear light: its colour under the sky.
    pub colour: [f32; 3],
    /// The depth at which hardly any of the bed shows, world units.
    pub clarity: f32,
    /// How strong its ripples are, 0 to 1.
    pub ripples: f32,
    /// How much it mirrors looked straight down on, 0 to 1.
    pub shine: f32,
    /// x, y, z, the depth under it, and how much foam lies there.
    pub corners: Vec<[f32; 5]>,
    pub triangles: Vec<[u32; 3]>,
}

/// All a map wears.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dressing {
    /// Drawn in place of the level's own sky.
    pub sky: Option<Dome>,
    /// In place of the level's own fog; `None` leaves that.
    pub fog: Option<Haze>,
    pub water: Vec<Pool>,
}

impl Dressing {
    pub fn is_empty(&self) -> bool {
        self.sky.is_none() && self.fog.is_none() && self.water.is_empty()
    }

    /// Refuses what the stage cannot draw.
    pub fn check(&self) -> Result<(), String> {
        if let Some(sky) = &self.sky {
            let size = sky.width as usize * sky.height as usize * 4;
            if !(2..=MAX_WIDTH).contains(&sky.width) || sky.width != 2 * sky.height || sky.rgba.len() != size {
                return Err(format!(
                    "a sky of {}x{} in {} bytes: it is twice as wide as high, {MAX_WIDTH} at the most",
                    sky.width,
                    sky.height,
                    sky.rgba.len()
                ));
            }
        }
        if let Some(fog) = &self.fog {
            let numbers = fog.colour.iter().chain([&fog.starts, &fog.full, &fog.thickest]);
            if !numbers.copied().all(f32::is_finite) || fog.full <= fog.starts || !(0.0..=1.0).contains(&fog.thickest) {
                return Err(format!("no fog is drawn by {fog:?}"));
            }
        }
        let corners: usize = self.water.iter().map(|p| p.corners.len()).sum();
        if corners > MAX_CORNERS {
            return Err(format!("water of {corners} corners; it draws {MAX_CORNERS}"));
        }
        for (i, pool) in self.water.iter().enumerate() {
            let look = pool.colour.iter().chain([&pool.clarity, &pool.ripples, &pool.shine]);
            if !look.chain(pool.corners.iter().flatten()).copied().all(f32::is_finite) || pool.clarity <= 0.0 {
                return Err(format!("water {i}: a number of it cannot be drawn"));
            }
            if pool.triangles.iter().flatten().any(|&c| c as usize >= pool.corners.len()) {
                return Err(format!("water {i}: a triangle names a corner that is not there"));
            }
        }
        Ok(())
    }
}

/// What every dressing is drawn with, made once.
struct Pipes {
    layout: wgpu::BindGroupLayout,
    depth: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    sky: wgpu::RenderPipeline,
    fog: wgpu::RenderPipeline,
    water: wgpu::RenderPipeline,
    formats: (wgpu::TextureFormat, wgpu::TextureFormat),
}

/// One dressing's picture and water on the GPU.
struct Worn {
    group: wgpu::BindGroup,
    /// The corners, the indices and how many.
    water: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
}

/// A [`Dressing`] as a stage. Its GPU side is made at its first draw, the
/// pipelines once for every dressing it is given.
#[derive(Default)]
pub struct DressStage {
    dressing: Arc<Dressing>,
    fog: bool,
    sky: bool,
    pipes: Option<Pipes>,
    worn: Option<Worn>,
}

impl DressStage {
    /// Draws `dressing` from here on, its fog and its sky only when asked.
    pub fn wear(&mut self, dressing: &Arc<Dressing>, fog: bool, sky: bool) {
        (self.fog, self.sky) = (fog, sky);
        if !Arc::ptr_eq(&self.dressing, dressing) {
            self.dressing = Arc::clone(dressing);
            self.worn = None;
        }
    }

    /// Draws it on `on` over what is there, for a host with no frame of its
    /// own. Returns how many draws it made.
    pub fn lay(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera) -> usize {
        let dressing = Arc::clone(&self.dressing);
        if dressing.is_empty() {
            return 0;
        }
        if self.pipes.as_ref().is_some_and(|p| p.formats != (on.color_format, on.depth_format)) {
            (self.pipes, self.worn) = (None, None);
        }
        let pipes = self.pipes.get_or_insert_with(|| Pipes::new(on));
        let worn = self.worn.get_or_insert_with(|| pipes.worn(on, &dressing));
        // One view a frame draws this, so the queue's write is this frame's.
        on.queue.write_buffer(&pipes.uniform, 0, &bytes(&uniform(&dressing, self.fog, camera)));
        let colour = [Some(wgpu::RenderPassColorAttachment {
            view: &on.color,
            depth_slice: None,
            resolve_target: None,
            ops: kept(),
        })];
        let mut draws = 0;
        if self.fog && dressing.fog.is_some_and(|f| f.thickest > 0.0) {
            let depth = on.depth.texture().create_view(&wgpu::TextureViewDescriptor {
                label: Some("dressing depth"),
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            });
            let scene = on.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("dressing depth"),
                layout: &pipes.depth,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&depth) }],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dressing fog"),
                color_attachments: &colour,
                ..Default::default()
            });
            pass.set_pipeline(&pipes.fog);
            pass.set_bind_group(0, &worn.group, &[]);
            pass.set_bind_group(1, &scene, &[]);
            pass.draw(0..3, 0..1);
            draws += 1;
        }
        let sky = self.sky && dressing.sky.is_some();
        if !sky && worn.water.is_none() {
            return draws;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dressing sky and water"),
            color_attachments: &colour,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &on.depth,
                depth_ops: Some(kept()),
                stencil_ops: on.depth_format.has_stencil_aspect().then(kept),
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &worn.group, &[]);
        if sky {
            pass.set_pipeline(&pipes.sky);
            pass.draw(0..3, 0..1);
            draws += 1;
        }
        if let Some((corners, indices, count)) = &worn.water {
            pass.set_pipeline(&pipes.water);
            pass.set_vertex_buffer(0, corners.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*count, 0, 0..1);
            draws += 1;
        }
        draws
    }
}

const UNIFORM: usize = 44;
/// Floats a corner of the water has in its buffer.
const CORNER: usize = 11;

fn bytes(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn uniform(dressing: &Dressing, fog: bool, camera: &RenderCamera) -> [f32; UNIFORM] {
    // The way at view depth 1: what the picture's rays are steps between.
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let long = dot(camera.forward, camera.forward).sqrt().max(1e-6);
    let at = |ndc| {
        let way = camera.ray(ndc).1;
        let deep = (dot(way, camera.forward) / long).max(1e-6);
        way.map(|v| v / deep)
    };
    let middle = at([0.0, 0.0]);
    let step = |to: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| to[i] - middle[i]) };
    let (right, top) = (step(at([1.0, 0.0])), step(at([0.0, 1.0])));
    let fog = dressing.fog.filter(|_| fog).unwrap_or(Haze::CLEAR);
    let mut out = [0.0; UNIFORM];
    for (i, v) in camera.view_projection().into_iter().flatten().enumerate() {
        out[i] = v;
    }
    let mut row = |n: usize, xyz: [f32; 3], w: f32| {
        out[16 + 4 * n..19 + 4 * n].copy_from_slice(&xyz);
        out[19 + 4 * n] = w;
    };
    row(0, camera.position, camera.far);
    row(1, middle, 0.0);
    row(2, right, 0.0);
    row(3, top, 0.0);
    row(4, [frame_types::D24_SCALE, f32::from(u8::from(dressing.sky.is_some())), 0.0], 0.0);
    row(5, fog.colour, fog.thickest);
    row(6, [fog.starts, fog.full, 0.0], 0.0);
    out
}

fn filled(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages, bytes: &[u8]) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len() as u64,
        usage,
        mapped_at_creation: true,
    });
    buffer.slice(..).get_mapped_range_mut().expect("mapped at creation").copy_from_slice(bytes);
    buffer.unmap();
    buffer
}

impl Pipes {
    fn new(on: &Attached) -> Pipes {
        let device = &on.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dressing"),
            source: wgpu::ShaderSource::Wgsl(include_str!("dress.wgsl").into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let texture = |sample_type| wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let block = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let colours = texture(wgpu::TextureSampleType::Float { filterable: true });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dressing"),
            entries: &[
                entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, block),
                entry(1, wgpu::ShaderStages::FRAGMENT, colours),
                entry(2, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let depth = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dressing depth"),
            entries: &[entry(0, wgpu::ShaderStages::FRAGMENT, texture(wgpu::TextureSampleType::Depth))],
        });
        let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32x2];
        let corners = [Some(wgpu::VertexBufferLayout {
            array_stride: (CORNER * 4) as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &corner,
        })];
        let groups = [Some(&layout), Some(&depth)];
        let pipeline = |name: &str, fragment: &str| {
            let (fog, water) = (fragment == "fs_fog", fragment == "fs_water");
            let bound = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(name),
                bind_group_layouts: &groups[..if fog { 2 } else { 1 }],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&bound),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(if water { "vs_water" } else { "vs_full" }),
                    compilation_options: Default::default(),
                    buffers: &corners[..usize::from(water)],
                },
                primitive: wgpu::PrimitiveState::default(),
                // The fog reads the depth, so it has none of its own.
                depth_stencil: (!fog).then(|| wgpu::DepthStencilState {
                    format: on.depth_format,
                    depth_write_enabled: Some(water),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: on.color_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        // The picture's alpha is the frame's own.
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (sky, fog) = (pipeline("dressing sky", "fs_sky"), pipeline("dressing fog", "fs_fog"));
        let water = pipeline("dressing water", "fs_water");
        Pipes {
            sky,
            fog,
            water,
            layout,
            depth,
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("dressing"),
                size: (UNIFORM * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("dressing sky"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            formats: (on.color_format, on.depth_format),
        }
    }

    fn worn(&self, on: &Attached, dressing: &Dressing) -> Worn {
        let device = &on.device;
        // Without a sky of its own the water needs something bound.
        let none = Dome { width: 2, height: 1, rgba: vec![0; 8] };
        let dome = dressing.sky.as_ref().unwrap_or(&none);
        let size = wgpu::Extent3d { width: dome.width, height: dome.height, depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dressing sky"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        on.queue.write_texture(
            texture.as_image_copy(),
            &dome.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(dome.width * 4),
                rows_per_image: Some(dome.height),
            },
            size,
        );
        let picture = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("dressing"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&picture) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let (corners, indices) = water(&dressing.water);
        let water = (!indices.is_empty()).then(|| {
            let bytes_of: Vec<u8> = indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
            (
                filled(device, "dressing water", wgpu::BufferUsages::VERTEX, &bytes(&corners)),
                filled(device, "dressing water", wgpu::BufferUsages::INDEX, &bytes_of),
                indices.len() as u32,
            )
        });
        Worn { group, water }
    }
}

/// All of the water as one mesh: each corner with its body's look.
fn water(pools: &[Pool]) -> (Vec<f32>, Vec<u32>) {
    let (mut corners, mut indices) = (Vec::new(), Vec::new());
    for pool in pools {
        let first = (corners.len() / CORNER) as u32;
        let [r, g, b] = pool.colour;
        for [x, y, z, depth, foam] in &pool.corners {
            corners.extend([*x, *y, *z, *depth, *foam, r, g, b, pool.clarity, pool.ripples, pool.shine]);
        }
        indices.extend(pool.triangles.iter().flatten().map(|i| first + i));
    }
    (corners, indices)
}

fn kept<V>() -> wgpu::Operations<V> {
    wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
}

impl LevelLayer for DressStage {
    fn name(&self) -> &'static str {
        "the map's own sky, fog and water"
    }

    fn draw(
        &mut self,
        on: &Attached,
        encoder: &mut wgpu::CommandEncoder,
        camera: &RenderCamera,
        _: &ViewInputs,
    ) -> usize {
        self.lay(on, encoder, camera)
    }
}

#[cfg(test)]
#[path = "dress_tests.rs"]
mod tests;
