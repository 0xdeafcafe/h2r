//! Anti-Aliasing: Edge (docs/engine/native-render/post/graphics-options.md, "How it
//! works"): SMAA 1x as three full-screen passes on the scene's colour,
//! after the last game view's last op and before the HUD and the UI. Edge
//! detection on luma writes the edges, the blend weights pass reads them
//! with SMAA's area and search tables ([`AREA`], [`SEARCH`]: the project's
//! own precomputed data, `data/smaa/`, licence beside it), and the
//! neighbourhood blend writes to a separate target. With Glamour the
//! blend feeds the grade directly. In isolation it reads a scene copy.
//!
//! It needs no motion vectors and nothing from the guest or the scene: it
//! reads and writes pixels, so the walk's hashes do not move with it.
//! The shader is `smaa.wgsl`, a port of the project's `SMAA.hlsl` without
//! the diagonal pattern search.

use wgpu::util::DeviceExt;

use crate::frame_graph::targets::{COLOUR_FORMAT, Target};

/// SMAA's area table: 160x560, RG8, top row first.
pub const AREA: &[u8] = include_bytes!("../data/smaa/AreaTex.bin");
pub const AREA_SIZE: (u32, u32) = (160, 560);
/// SMAA's search table: 64x16, R8.
pub const SEARCH: &[u8] = include_bytes!("../data/smaa/SearchTex.bin");
pub const SEARCH_SIZE: (u32, u32) = (64, 16);

/// Passes one application records.
pub const PASSES: u64 = 3;

const EDGES_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg8Unorm;
const WEIGHTS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The pipelines and tables, made once, and the textures of the size last
/// drawn.
pub struct Smaa {
    layout: wgpu::BindGroupLayout,
    edges: wgpu::RenderPipeline,
    weights: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    area: wgpu::TextureView,
    search: wgpu::TextureView,
    sized: Option<Sized>,
}

/// What depends on the scene's size.
struct Sized {
    size: (u32, u32),
    edges: wgpu::TextureView,
    weights: wgpu::TextureView,
    /// The destination before Glamour, or a source copy for in-place AA.
    scratch: wgpu::Texture,
    scratch_view: wgpu::TextureView,
    metrics: wgpu::Buffer,
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn table(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, size: (u32, u32), format: wgpu::TextureFormat, data: &[u8]) -> wgpu::TextureView {
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            data,
        )
        .create_view(&Default::default())
}

fn target(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    gfx::texture_memory::SMAA.create(device, &wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

impl Smaa {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("SMAA"),
            source: wgpu::ShaderSource::Wgsl(include_str!("smaa.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("SMAA inputs"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(2),
                texture_entry(3),
                texture_entry(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("SMAA"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |label: &str, entry: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            edges: pipe("SMAA edges", "fs_edges", EDGES_FORMAT),
            weights: pipe("SMAA blend weights", "fs_weights", WEIGHTS_FORMAT),
            blend: pipe("SMAA blend", "fs_blend", COLOUR_FORMAT),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("SMAA"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            area: table(device, queue, "SMAA area", AREA_SIZE, wgpu::TextureFormat::Rg8Unorm, AREA),
            search: table(device, queue, "SMAA search", SEARCH_SIZE, wgpu::TextureFormat::R8Unorm, SEARCH),
            layout,
            sized: None,
        }
    }

    fn sized(&mut self, device: &wgpu::Device, size: (u32, u32)) -> &Sized {
        if self.sized.as_ref().is_none_or(|s| s.size != size) {
            let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
            let view = |t: &wgpu::Texture| t.create_view(&Default::default());
            let scratch = target(device, "SMAA scene scratch", size, COLOUR_FORMAT, attachment | wgpu::TextureUsages::COPY_DST);
            let metrics = [1.0 / size.0 as f32, 1.0 / size.1 as f32, size.0 as f32, size.1 as f32];
            self.sized = Some(Sized {
                size,
                edges: view(&target(device, "SMAA edges", size, EDGES_FORMAT, attachment)),
                weights: view(&target(device, "SMAA blend weights", size, WEIGHTS_FORMAT, attachment)),
                scratch_view: view(&scratch),
                scratch,
                metrics: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("SMAA metrics"),
                    contents: bytemuck::cast_slice(&metrics),
                    usage: wgpu::BufferUsages::UNIFORM,
                }),
            });
        }
        self.sized.as_ref().expect("sized above")
    }

    /// Records the three passes on `encoder`: `scene`'s colour smoothed in
    /// place. Returns the passes recorded ([`PASSES`]).
    pub fn apply(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, scene: &Target) -> u64 {
        assert_eq!(scene.format, COLOUR_FORMAT, "smaa: the scene's colour is {:?}", scene.format);
        assert_eq!(scene.level, 0, "smaa: the scene's colour is mip level {}", scene.level);
        self.apply_to(device, encoder, &scene.texture, &scene.view)
    }

    /// Smooth mip zero of a single-sample RGBA8 colour texture through its
    /// unorm view. The texture must allow copies out and render attachments.
    pub fn apply_to(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        unorm: &wgpu::TextureView,
    ) -> u64 {
        let size = (texture.width(), texture.height());
        self.sized(device, size);
        let sized = self.sized.as_ref().expect("sized above");
        encoder.copy_texture_to_texture(
            texture.as_image_copy(),
            sized.scratch.as_image_copy(),
            wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        );
        self.record(device, encoder, sized, &sized.scratch_view, unorm)
    }

    /// Sample scene colour directly and leave the result in the scratch
    /// target for the immediately following grade, which writes the scene.
    pub(crate) fn for_grade(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Target,
    ) -> (u64, wgpu::TextureView) {
        assert_eq!(scene.format, COLOUR_FORMAT);
        assert_eq!(scene.level, 0);
        self.sized(device, scene.size);
        let sized = self.sized.as_ref().expect("sized above");
        let count = self.record(device, encoder, sized, &scene.view, &sized.scratch_view);
        (count, sized.scratch_view.clone())
    }

    fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sized: &Sized,
        source: &wgpu::TextureView,
        destination: &wgpu::TextureView,
    ) -> u64 {
        let group = |a: &wgpu::TextureView, b: &wgpu::TextureView, c: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("SMAA inputs"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: sized.metrics.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(a) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(b) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(c) },
                ],
            })
        };
        let mut pass = |label: &'static str, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, to: &wgpu::TextureView| {
            // All three draws cover the attachment and write every channel.
            let load = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps(label).render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        // The unused slots of each pass hold a table that is not written
        // by it. Only passes 1 and 3 read the scene.
        let detect = group(source, &self.area, &self.search);
        pass("SMAA edges", &self.edges, &detect, &sized.edges);
        let weigh = group(&sized.edges, &self.area, &self.search);
        pass("SMAA blend weights", &self.weights, &weigh, &sized.weights);
        let blend = group(source, &sized.weights, &self.search);
        pass("SMAA blend", &self.blend, &blend, destination);
        PASSES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_graph::targets::Targets;
    use crate::render_scale::RenderScale;
    use frame_types::TargetRef;

    #[test]
    fn the_tables_are_the_projects_sizes() {
        assert_eq!(AREA.len() as u32, AREA_SIZE.0 * AREA_SIZE.1 * 2);
        assert_eq!(SEARCH.len() as u32, SEARCH_SIZE.0 * SEARCH_SIZE.1);
    }

    #[test]
    fn smaa_shader_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("smaa.wgsl")).unwrap();
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    /// The scene's colour (`size` is the 1x frame) filled by `pixel`,
    /// smoothed, and read back.
    fn smoothed(ctx: &gfx::GfxContext, pixel: &dyn Fn(u32, u32) -> [u8; 4]) -> (Vec<u8>, Vec<u8>, (u32, u32)) {
        let mut targets = Targets::new(RenderScale::ONE);
        let scene = targets.get(&ctx.device, TargetRef::SceneColour).expect("scene colour");
        let (w, h) = scene.size;
        let mut before = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                before.extend_from_slice(&pixel(x, y));
            }
        }
        ctx.queue.write_texture(
            scene.image_copy(),
            &before,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let mut smaa = Smaa::new(&ctx.device, &ctx.queue);
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        assert_eq!(smaa.apply(&ctx.device, &mut encoder, &scene), PASSES);
        ctx.queue.submit([encoder.finish()]);
        let after = gfx::readback::read_texture(ctx, &scene.texture, wgpu::TextureAspect::All, 4, scene.size);
        (before, after, scene.size)
    }

    #[test]
    fn edge_to_glamour_matches_two_in_place_stages_byte_for_byte() {
        use crate::glamour::{self, Glamour, Input, Look};

        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let (device, queue) = (&ctx.device, &ctx.queue);
        let mut aa = Smaa::new(device, queue);
        let mut grade = Glamour::new(device);
        // Alternate paths and replace the targets. A stale input, wrong
        // channel order, half-texel shift or missed border changes the bytes.
        for (w, h) in [(129u32, 73u32), (96, 64)] {
            let scene = Target::new(device, "SMAA grade test", (w, h), COLOUR_FORMAT, 1);
            let mut pixels = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    let bright = x < 9 + y / 3 || x == w - 1 || y == h - 1;
                    pixels.extend_from_slice(&[if bright { 255 } else { 12 }, y as u8, (x * 3) as u8, (x + y) as u8]);
                }
            }
            let mut run = |direct: bool| {
                queue.write_texture(
                    scene.image_copy(),
                    &pixels,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                    scene.texture.size(),
                );
                let mut encoder = device.create_command_encoder(&Default::default());
                let look = Look::GLAMOUR;
                let sun = Some([0.63, 0.15]);
                let count = if direct {
                    let (passes, input) = aa.for_grade(device, &mut encoder, &scene);
                    assert_eq!(passes, PASSES);
                    grade.record(device, &mut encoder, &scene, None, &look, sun, None, Input::Smoothed(&input))
                } else {
                    assert_eq!(aa.apply(device, &mut encoder, &scene), PASSES);
                    grade.apply(device, &mut encoder, &scene, None, &look, sun, None)
                };
                assert_eq!(count, glamour::PASSES);
                queue.submit([encoder.finish()]);
                gfx::readback::read_texture(&ctx, &scene.texture, wgpu::TextureAspect::All, 4, scene.size)
            };
            let direct = run(true);
            let reference = run(false);
            assert!(reference != pixels, "the fixture must exercise post processing");
            assert_eq!(direct.iter().zip(&reference).position(|(a, b)| a != b), None, "first differing byte at {w}x{h}");
        }
    }

    #[test]
    fn a_slanted_edge_gets_intermediate_values_and_a_flat_field_does_not_change() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        // White left of a line that moves one pixel right every third row.
        let edge = |y: u32| 200 + y / 3;
        let slanted = |x: u32, y: u32| if x < edge(y) { [255, 255, 255, 255] } else { [0, 0, 0, 255] };
        let (before, after, (w, h)) = smoothed(&ctx, &slanted);
        let at = |v: &[u8], x: u32, y: u32| v[((y * w + x) * 4) as usize];
        let mut between = 0;
        for y in 8..h - 8 {
            for x in 0..w {
                let near = x.abs_diff(edge(y)) <= 3;
                if near {
                    between += usize::from(at(&after, x, y) > 0 && at(&after, x, y) < 255);
                } else {
                    assert_eq!(at(&after, x, y), at(&before, x, y), "({x}, {y}) is away from the edge");
                }
            }
        }
        assert!(between > 100, "only {between} pixels on the edge are blended");

        let (before, after, _) = smoothed(&ctx, &|_, _| [90, 120, 200, 255]);
        assert_eq!(before, after, "a flat field is unchanged");
    }
}
