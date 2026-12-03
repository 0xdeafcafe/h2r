//! Textured full-target blits: the host half of `Swap`, and of
//! `CopyRects`/`Resolve` when a plain texture copy is not possible (different
//! host formats or sizes, or forced-opaque `X8` formats).

use std::collections::HashMap;

use wgpu::util::DeviceExt;

use crate::context::GfxContext;

/// Options for one blit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlitOptions<'a> {
    /// Source rectangle in normalised texture coordinates: `[x, y, w, h]`.
    pub src_rect: [f32; 4],
    /// Linear (true) or nearest (false) sampling.
    pub linear: bool,
    /// Force output alpha to 1.
    pub force_opaque: bool,
    /// Optional DAC ramp: 256 red, green and blue bytes.
    pub gamma: Option<&'a [u8; 768]>,
    /// The destination rectangle in pixels, `[x, y, w, h]`: the source
    /// drawn over that part of the destination only, the rest kept (the
    /// pass loads instead of clearing). `None` covers the whole
    /// destination and clears it first.
    pub dst_rect: Option<[u32; 4]>,
    /// An ellipse in destination pixels, `[centre x, centre y, radius x,
    /// radius y]`: the source drawn inside it only, the rest of the
    /// destination kept (set `dst_rect` too, so the pass loads). A
    /// non-positive radius is no ellipse.
    pub ring: Option<[f32; 4]>,
    /// Darken instead of copy: black drawn over the destination outside
    /// `ring` (which must be set), with the alpha `shade.0` (0 to 1) from
    /// `shade.1` ring radii out and rising to 0 at the ring's edge. The
    /// source is not read. `None` copies.
    pub shade: Option<(f32, f32)>,
}

impl Default for BlitOptions<'_> {
    fn default() -> Self {
        Self { src_rect: [0.0, 0.0, 1.0, 1.0], linear: false, force_opaque: false, gamma: None, dst_rect: None, ring: None, shade: None }
    }
}

/// Draws a source texture over an entire destination view.
pub struct Blitter {
    module: wgpu::ShaderModule,
    bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    pipelines: HashMap<(wgpu::TextureFormat, bool), wgpu::RenderPipeline>,
    nearest: wgpu::Sampler,
    linear: wgpu::Sampler,
}

impl Blitter {
    /// Creates the blit shader and samplers.
    pub fn new(ctx: &GfxContext) -> Self {
        Self::on_device(&ctx.device)
    }

    /// [`Blitter::new`] from the device alone, for a caller that holds no
    /// context (a pass recorded on the frame's device).
    pub fn on_device(d: &wgpu::Device) -> Self {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/blit.wgsl").into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit"),
            entries: &[
                entry(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                ),
                entry(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(2, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blit"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let sampler = |filter| {
            d.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: filter,
                min_filter: filter,
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                ..Default::default()
            })
        };
        Self {
            module,
            bgl,
            layout,
            pipelines: HashMap::new(),
            nearest: sampler(wgpu::FilterMode::Nearest),
            linear: sampler(wgpu::FilterMode::Linear),
        }
    }

    /// Records a pass drawing `src` over all of `dst` (a single-sampled
    /// colour view of format `dst_format`).
    pub fn blit(
        &mut self,
        ctx: &GfxContext,
        encoder: &mut wgpu::CommandEncoder,
        src: &wgpu::TextureView,
        dst: &wgpu::TextureView,
        dst_format: wgpu::TextureFormat,
        opts: BlitOptions<'_>,
    ) {
        self.blit_on(&ctx.device, encoder, src, dst, dst_format, opts);
    }

    /// [`Blitter::blit`] from the device alone.
    pub fn blit_on(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        src: &wgpu::TextureView,
        dst: &wgpu::TextureView,
        dst_format: wgpu::TextureFormat,
        opts: BlitOptions<'_>,
    ) {
        let (module, layout) = (&self.module, &self.layout);
        let shaded = opts.shade.is_some() && opts.ring.is_some();
        let pipeline = self.pipelines.entry((dst_format, shaded)).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("blit"),
                layout: Some(layout),
                vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: dst_format,
                        blend: shaded.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let mut params = vec![
            opts.src_rect[0],
            opts.src_rect[1],
            opts.src_rect[2],
            opts.src_rect[3],
            if opts.force_opaque { 1.0 } else { 0.0 },
            if opts.gamma.is_some() { 1.0 } else { 0.0 },
            opts.shade.filter(|_| shaded).map_or(0.0, |(a, _)| a.clamp(0.0, 1.0)),
            opts.shade.map_or(0.0, |(_, feather)| feather.max(1e-3)),
        ];
        params.extend_from_slice(&opts.ring.filter(|r| r[2] > 0.0 && r[3] > 0.0).unwrap_or([0.0; 4]));
        for i in 0..256 {
            let channel = |c: usize| opts.gamma.map_or(i as f32 / 255.0, |g| g[c * 256 + i] as f32 / 255.0);
            params.extend_from_slice(&[channel(0), channel(1), channel(2), 0.0]);
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blit params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blit"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(if opts.linear { &self.linear } else { &self.nearest }),
                },
            ],
        });
        crate::churn::pass();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: match opts.dst_rect {
                        Some(_) => wgpu::LoadOp::Load,
                        None => wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: crate::timing::pass_stamps("blit").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        if let Some([x, y, w, h]) = opts.dst_rect {
            // The triangle covers the viewport it is drawn in: mapping the
            // viewport to the rectangle puts the source in it, scaled,
            // rather than cropping a whole-target draw (the scissor holds
            // the rectangle's edges against the remap's rounding).
            pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.draw(0..3, 0..1);
    }
}
