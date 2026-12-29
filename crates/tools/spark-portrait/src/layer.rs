//! Him alone over a page that has not changed: the window's last picture is
//! kept without him, so that he can float while nothing else is built or
//! drawn (docs/apps/studio/spark.md, "What the float costs").

use spark_motion::{Shape, pulse};
use wgpu::util::DeviceExt;

/// Him, for one picture of the window.
#[derive(Clone, Copy)]
pub struct Put<'a> {
    pub picture: &'a wgpu::Texture,
    /// Left, top, right, bottom in points, as [`crate::Drawn`] says.
    pub rect: [f32; 4],
    /// Pixels a point.
    pub scale: f32,
    /// How much of him shows, 0 to 1.
    pub seen: f32,
    /// The light that goes out behind him, in points, and the part of the
    /// window it does not go over: his box.
    pub rings: &'a [Shape],
    pub but: Option<[f32; 4]>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Numbers {
    rect: [f32; 4],
    size: [f32; 4],
}

struct Pipes {
    format: wgpu::TextureFormat,
    page: wgpu::RenderPipeline,
    him: wgpu::RenderPipeline,
    rings: wgpu::RenderPipeline,
}

/// A corner of a ring, in the target's pixels.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Corner {
    at: [f32; 2],
    ink: [f32; 4],
}

/// The window's last picture without him.
#[derive(Default)]
pub struct Layer {
    pipes: Option<Pipes>,
    page: Option<wgpu::Texture>,
    /// It is what the window shows.
    holds: bool,
}

impl Layer {
    /// What the page is drawn into, in place of a window's picture that is
    /// like `target`.
    pub fn page(&mut self, device: &wgpu::Device, target: &wgpu::Texture) -> wgpu::TextureView {
        if self.page.as_ref().is_none_or(|p| p.size() != target.size() || p.format() != target.format()) {
            self.page = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("the page without him"),
                size: target.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: target.format(),
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }));
        }
        self.holds = true;
        let page = self.page.as_ref().unwrap_or(target);
        page.create_view(&Default::default())
    }

    /// The kept page no longer is what the window shows, and its memory goes.
    pub fn forget(&mut self) {
        (self.page, self.holds) = (None, false);
    }

    /// Whether the page that is kept is what the window shows.
    pub fn keeps(&self) -> bool {
        self.holds
    }

    /// Whether a page for a window's picture like `target` is kept.
    pub fn has(&self, target: &wgpu::Texture) -> bool {
        self.holds && self.page.as_ref().is_some_and(|p| p.size() == target.size() && p.format() == target.format())
    }

    /// The kept page into `target`, and him over it.
    pub fn put(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture, him: Option<Put<'_>>) {
        self.draw(device, encoder, target, true, him);
    }

    /// Him over a page that was drawn into `target` itself: a window that
    /// draws all the time copies nothing. What was kept is old by now.
    pub fn over(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture, him: Put<'_>) {
        self.holds = false;
        self.draw(device, encoder, target, false, Some(him));
    }

    fn draw(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture, whole: bool, him: Option<Put<'_>>) {
        let format = target.format();
        if self.pipes.as_ref().is_none_or(|p| p.format != format) {
            self.pipes = Some(pipes(device, format));
        }
        let Some(pipes) = &self.pipes else { return };
        let page = self.page.as_ref().filter(|_| whole);
        let size = [target.width() as f32, target.height() as f32];
        let bound = |pipe: &wgpu::RenderPipeline, picture: &wgpu::Texture, rect: [f32; 4], seen: f32| {
            let linear = f32::from(u8::from(format.is_srgb()));
            let numbers = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("spark layer"),
                contents: bytemuck::bytes_of(&Numbers { rect, size: [size[0], size[1], seen, linear] }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("spark layer"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: numbers.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&picture.create_view(&Default::default())) },
                ],
            })
        };
        let page = page.map(|page| bound(&pipes.page, page, [0.0, 0.0, size[0], size[1]], 1.0));
        let his = him.map(|him| bound(&pipes.him, him.picture, him.rect.map(|v| (v * him.scale).round()), him.seen));
        let rings = him.filter(|him| !him.rings.is_empty()).map(|him| {
            let corners: Vec<Corner> = him.rings.iter().flat_map(|shape| {
                [0, 1, 2, 0, 2, 3].map(|n| Corner { at: shape.points[n].map(|v| v * him.scale), ink: shape.inks[n] })
            }).collect();
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("spark rings"),
                contents: bytemuck::cast_slice(&corners),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let but = him.but.map(|b| b.map(|v| (v * him.scale).round()));
            (buffer, corners.len() as u32, pulse::around([0.0, 0.0, size[0], size[1]], but))
        });
        let view = target.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("the page and him"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: if whole { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        if let Some(page) = &page {
            pass.set_pipeline(&pipes.page);
            pass.set_bind_group(0, page, &[]);
            pass.draw(0..4, 0..1);
        }
        if let Some(his) = &his {
            if let Some((corners, count, pieces)) = rings {
                pass.set_pipeline(&pipes.rings);
                pass.set_bind_group(0, his, &[]);
                pass.set_vertex_buffer(0, corners.slice(..));
                for piece in pieces {
                    let [l, t, r, b] = piece.map(|v| v as u32);
                    pass.set_scissor_rect(l, t, r - l, b - t);
                    pass.draw(0..count, 0..1);
                }
                pass.set_scissor_rect(0, 0, target.width(), target.height());
            }
            pass.set_pipeline(&pipes.him);
            pass.set_bind_group(0, his, &[]);
            pass.draw(0..4, 0..1);
        }
    }
}

fn pipes(device: &wgpu::Device, format: wgpu::TextureFormat) -> Pipes {
    let source = wgpu::ShaderSource::Wgsl(include_str!("layer.wgsl").into());
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("spark layer"), source });
    // Both read the same two things.
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty, count: None };
    let reads = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("spark layer"),
        entries: &[
            entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            entry(1, wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            }),
        ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("spark layer"),
        bind_group_layouts: &[Some(&reads)],
        immediate_size: 0,
    });
    let pipe = |entry, vertex, blend| {
        let corners = wgpu::VertexBufferLayout {
            array_stride: size_of::<Corner>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4],
        };
        // A picture has no corners of its own.
        let (strip, buffers) = (vertex == "vs", [Some(corners)]);
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some(vertex), compilation_options: Default::default(), buffers: &buffers[usize::from(strip)..] },
            primitive: wgpu::PrimitiveState { topology: if strip { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList }, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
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
    let over = Some(wgpu::BlendState::ALPHA_BLENDING);
    Pipes { format, page: pipe("page", "vs", None), him: pipe("him", "vs", over), rings: pipe("ring", "ring_corner", over) }
}
