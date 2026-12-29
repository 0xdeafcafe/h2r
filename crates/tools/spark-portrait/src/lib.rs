//! Guilty Spark's picture (docs/apps/studio/spark.md, "How he looks"): a
//! model and its maps in, a picture with clear ground out, as large as the
//! display's own pixels. The model is the person's own, or [`ball`]. The
//! light on him, his eye, his shadow and the glow are the numbers in
//! `body.wgsl` and `finish.wgsl`. [`layer`] draws him alone over a page that
//! has not changed.

mod ball;
pub mod layer;

use spark_motion::{Pose, monitor};
use wgpu::util::DeviceExt;

pub use ball::ball;

/// His picture: sRGB as numbers, and how solid each pixel is.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// He is drawn this many times larger each way, with [`SAMPLES`] to a
/// pixel, and made small.
const TIMES: u32 = 2;
const SAMPLES: u32 = 4;
const LARGE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The most pixels a side: a very large display is no reason to work more.
const MOST: u32 = 640;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    /// Forward, left and up.
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// A picture, four bytes a pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Rgba {
    pub size: [u32; 2],
    pub bytes: Vec<u8>,
}

/// All there is of him.
#[derive(Clone, Debug, PartialEq)]
pub struct Him {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// What he turns about.
    pub middle: [f32; 3],
    pub base: Rgba,
    /// How much of a mirror he is in red, how much shines by itself in green.
    pub sorts: Rgba,
    /// What the metal mirrors: right, left, up, down, behind and before the
    /// person, square and of one size.
    pub room: [Rgba; 6],
    /// The mirror's tint and strength straight on, and at the edge.
    pub mirror: [[f32; 4]; 2],
}

/// The mirror of his own metal: [`Him::mirror`].
pub const METAL: [[f32; 4]; 2] = [[1.0, 1.0, 1.0, 0.5], [1.0; 4]];

/// How large he is, and how fine the display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    /// How tall he is, in points.
    pub tall: f32,
    /// Pixels a point.
    pub scale: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Look {
    axes: [[f32; 4]; 3],
    middle: [f32; 4],
    eye: [f32; 4],
    mood: [f32; 4],
    place: [f32; 4],
    mirror: [[f32; 4]; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Finish {
    eye: [f32; 4],
    shade: [f32; 4],
    size: [f32; 4],
}

struct Targets {
    side: u32,
    many: wgpu::TextureView,
    large: wgpu::TextureView,
    depth: wgpu::TextureView,
    small: wgpu::Texture,
    finish: wgpu::BindGroup,
}

/// His model on the graphics card and the picture it is drawn into.
pub struct Portrait {
    body: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    middle: [f32; 3],
    mirror: [[f32; 4]; 2],
    look: wgpu::Buffer,
    maps: wgpu::BindGroup,
    ends: wgpu::Buffer,
    targets: Option<Targets>,
}

/// Where a picture that was drawn lies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    /// Left, top, right, bottom in points, on whole pixels.
    pub rect: [f32; 4],
    /// The picture is another texture than last time.
    pub fresh: bool,
}

/// The square his picture lies on, on whole pixels, and how far his middle
/// is from the square's, in halves of the square: right and up.
fn lies(pose: &Pose, size: Size) -> ([f32; 4], u32, [f32; 2]) {
    let square = monitor::square(pose, size.tall);
    let side = (((square[2] - square[0]) * size.scale).ceil() as u32).clamp(8, MOST);
    let from = [0, 1].map(|i| (pose.at[i] * size.scale - side as f32 * 0.5).round());
    let off = [0, 1].map(|i| (pose.at[i] * size.scale - from[i]) / side as f32 * 2.0 - 1.0);
    let rect = [from[0], from[1], from[0] + side as f32, from[1] + side as f32].map(|v| v / size.scale);
    (rect, side, [off[0], -off[1]])
}

impl Portrait {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, him: &Him) -> Self {
        let module = |label, source: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(source.into()) })
        };
        let (shader, small) = (module("spark body", include_str!("body.wgsl")), module("spark finish", include_str!("finish.wgsl")));
        let body = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("spark body"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(LARGE.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let finish = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("spark finish"),
            layout: None,
            vertex: wgpu::VertexState { module: &small, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &small,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let filled = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        let numbers = |label, size| {
            let usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let look = numbers("spark look", size_of::<Look>() as u64);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("spark maps"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let flat = |map: &Rgba| uploaded(device, queue, std::slice::from_ref(map)).create_view(&Default::default());
        let room = uploaded(device, queue, &him.room)
            .create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() });
        let (base, sorts) = (flat(&him.base), flat(&him.sorts));
        let maps = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("spark maps"),
            layout: &body.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: look.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&base) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&sorts) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&room) },
            ],
        });
        Self {
            vertices: filled("spark vertices", bytemuck::cast_slice(&him.vertices), wgpu::BufferUsages::VERTEX),
            indices: filled("spark indices", bytemuck::cast_slice(&him.indices), wgpu::BufferUsages::INDEX),
            count: him.indices.len() as u32,
            middle: him.middle,
            mirror: him.mirror,
            ends: numbers("spark finish", size_of::<Finish>() as u64),
            body,
            finish,
            look,
            maps,
            targets: None,
        }
    }

    /// Draw him at `pose`. [`Self::texture`] is the picture.
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pose: &Pose, size: Size) -> Drawn {
        let (rect, side, off) = lies(pose, size);
        let fresh = self.targets.as_ref().is_none_or(|t| t.side != side);
        if fresh {
            self.targets = Some(self.targets(device, side));
        }
        let Some(targets) = &self.targets else { return Drawn { rect, fresh } };
        // `basis` counts towards the person first.
        let axes = monitor::basis(pose).map(|[near, right, up]| [right, up, near, 0.0]);
        let [mx, my, mz] = self.middle;
        let [right, up, front] = monitor::EYE;
        let look = Look {
            axes,
            middle: [mx, my, mz, 1.0 / monitor::HALF],
            eye: [front, right, up, monitor::REACH],
            mood: [pose.glow, pose.open, pose.red, monitor::AWAY],
            place: [off[0], off[1], 0.0, 0.0],
            mirror: self.mirror,
        };
        let half = size.tall * 0.5;
        let eye = monitor::eye(pose, size.tall);
        let at = off.map(|v| v * monitor::REACH);
        let faces = axes[0][2].clamp(0.0, 1.0);
        let finish = Finish {
            eye: [at[0] + (eye[0] - pose.at[0]) / half, at[1] - (eye[1] - pose.at[1]) / half, pose.glow * faces * faces * pose.open.max(0.3), pose.red],
            // It goes against the float, and lies a little below him.
            shade: [at[0] - 1.6 * pose.float[0] / half, at[1] + 1.6 * pose.float[1] / half - 0.08, pose.glow, 0.0],
            size: [side as f32, monitor::REACH, TIMES as f32, 0.0],
        };
        queue.write_buffer(&self.look, 0, bytemuck::bytes_of(&look));
        queue.write_buffer(&self.ends, 0, bytemuck::bytes_of(&finish));
        let small = targets.small.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("spark") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("spark body"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.many,
                    depth_slice: None,
                    resolve_target: Some(&targets.large),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.body);
            pass.set_bind_group(0, &self.maps, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.count, 0, 0..1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("spark finish"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &small,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.finish);
            pass.set_bind_group(0, &targets.finish, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        Drawn { rect, fresh }
    }

    /// The picture, once he was drawn.
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.small)
    }

    fn targets(&self, device: &wgpu::Device, side: u32) -> Targets {
        let made = |label, side, format, sample_count, more| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | more,
                view_formats: &[],
            })
        };
        let (none, read) = (wgpu::TextureUsages::empty(), wgpu::TextureUsages::TEXTURE_BINDING);
        let view = |texture: wgpu::Texture| texture.create_view(&Default::default());
        let large = view(made("spark large", side * TIMES, LARGE, 1, read));
        let finish = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("spark finish"),
            layout: &self.finish.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.ends.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&large) },
            ],
        });
        Targets {
            side,
            many: view(made("spark samples", side * TIMES, LARGE, SAMPLES, none)),
            depth: view(made("spark depth", side * TIMES, DEPTH, SAMPLES, none)),
            small: made("spark picture", side, FORMAT, 1, read | wgpu::TextureUsages::COPY_SRC),
            large,
            finish,
        }
    }
}

/// Half as large each way, each pixel the middle of four.
fn halved(map: &Rgba) -> Rgba {
    let [w, h] = map.size;
    let size = [w, h].map(|s| (s / 2).max(1));
    let mut bytes = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    for y in 0..size[1] {
        for x in 0..size[0] {
            for c in 0..4 {
                let at = |dx: u32, dy: u32| {
                    let (x, y) = ((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1));
                    u32::from(map.bytes[((y * w + x) * 4 + c) as usize])
                };
                bytes.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
            }
        }
    }
    Rgba { size, bytes }
}

/// One texture of `layers`, with all its smaller sizes.
fn uploaded(device: &wgpu::Device, queue: &wgpu::Queue, layers: &[Rgba]) -> wgpu::Texture {
    let [width, height] = layers[0].size;
    let levels = width.max(height).ilog2() + 1;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("spark map"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: layers.len() as u32 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (n, layer) in layers.iter().enumerate() {
        let mut map = layer.clone();
        for level in 0..levels {
            let [width, height] = map.size;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level, origin: wgpu::Origin3d { x: 0, y: 0, z: n as u32 }, aspect: wgpu::TextureAspect::All },
                &map.bytes,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
            map = halved(&map);
        }
    }
    texture
}

#[cfg(test)]
mod tests;
