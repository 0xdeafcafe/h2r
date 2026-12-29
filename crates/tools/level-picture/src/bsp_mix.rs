//! Combine BSP groups drawn from the same camera. Work in the renderer's
//! gamma space, using the W-buffer that the world and the water write.
//!
//! Neighbouring BSPs both have the ground and the cliffs where they meet, and
//! no two pictures of one surface have quite the same depth: the vertices are
//! packed against each BSP's own bounds, and a sketch's pass
//! (`native_render`'s `world.wgsl`) neither snaps its vertices to a sixteenth
//! of a pixel nor sums their places as a material's program does. So a surface
//! that two groups have is told by a margin, and goes to the first of them.

use native_render::HostedFrame;
use native_render::frame_graph::targets::COLOUR_FORMAT;

const WGSL: &str = "
@group(0) @binding(0) var full: texture_2d<f32>;
@group(0) @binding(1) var full_z: texture_depth_2d;
@group(0) @binding(2) var faded: texture_2d<f32>;
@group(0) @binding(3) var faded_z: texture_depth_2d;
@group(0) @binding(4) var highlight: texture_2d<f32>;
@group(0) @binding(5) var highlight_z: texture_depth_2d;

struct Corner {
    @builtin(position) at: vec4f,
    @location(0) @interpolate(flat) present: u32,
}
@vertex fn vs(@builtin(vertex_index) i: u32, @builtin(instance_index) present: u32) -> Corner {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Corner(vec4f(p * 2.0 - 1.0, 0.0, 1.0), present);
}

// How much nearer a group is before it covers another, on a surface that faces
// the eye: 170 steps of the W-buffer, a hundredth of a unit at a far of 1024.
const SLACK: f32 = 1e-5;
// And of what the depth changes by from a pixel to the next, on one that does
// not: more than a snapped vertex moves it.
const SLANT: f32 = 0.5;

// What `depths` change by at `p` from a pixel to the next along `d`. The
// smaller side's, so the edge of a surface is no slant.
fn step_along(depths: texture_depth_2d, p: vec2i, d: vec2i) -> f32 {
    let z = textureLoad(depths, p, 0);
    let back = p - d;
    let on = p + d;
    let size = vec2i(textureDimensions(depths));
    if any(back < vec2i(0)) && any(on >= size) { return 0.0; }
    if any(back < vec2i(0)) { return abs(textureLoad(depths, on, 0) - z); }
    if any(on >= size) { return abs(textureLoad(depths, back, 0) - z); }
    return min(abs(textureLoad(depths, on, 0) - z), abs(textureLoad(depths, back, 0) - z));
}

fn slant(depths: texture_depth_2d, p: vec2i) -> f32 {
    return step_along(depths, p, vec2i(1, 0)) + step_along(depths, p, vec2i(0, 1));
}

fn margin(depths: texture_depth_2d, p: vec2i) -> f32 {
    return SLACK + SLANT * slant(depths, p);
}

// A shared surface goes to the highlight, then the current BSP.
// Missing pairs are bound to the first picture but never enter the depth test.
fn visible(p: vec2i, present: u32) -> u32 {
    var nearest = SKY_DEPTH;
    var group = 0u;
    if (present & 4u) != 0u {
        let z = textureLoad(highlight_z, p, 0);
        if z < nearest { nearest = z; group = 4u; }
    }
    if (present & 1u) != 0u {
        let z = textureLoad(full_z, p, 0);
        if z < nearest && (group == 0u || z < nearest - margin(full_z, p)) { nearest = z; group = 1u; }
    }
    if (present & 2u) != 0u {
        let z = textureLoad(faded_z, p, 0);
        if z < nearest && (group == 0u || z < nearest - margin(faded_z, p)) { group = 2u; }
    }
    return group;
}

// The pixel beside `p` where the current BSP has the surface that the faded
// group has at `p`, or `p` where it has none. A snapped edge ends a line of
// pixels sooner in one picture than in the other, and the faded group shows
// there as a thin dark line.
fn carried_on(p: vec2i, present: u32) -> vec2i {
    if (present & 1u) == 0u { return p; }
    let z = textureLoad(faded_z, p, 0);
    let off = margin(faded_z, p) + slant(faded_z, p);
    let last = vec2i(textureDimensions(full_z)) - vec2i(1);
    var beside = array<vec2i, 4>(vec2i(0, 1), vec2i(0, -1), vec2i(1, 0), vec2i(-1, 0));
    for (var i = 0u; i < 4u; i++) {
        let q = clamp(p + beside[i], vec2i(0), last);
        let near = textureLoad(full_z, q, 0);
        if near < SKY_DEPTH && abs(near - z) <= off { return q; }
    }
    return p;
}

fn colour(p: vec2i, group: u32, present: u32) -> vec4f {
    if group == 2u {
        let q = carried_on(p, present);
        if any(q != p) { return vec4f(textureLoad(full, q, 0).rgb, 1.0); }
        let grey = dot(textureLoad(faded, p, 0).rgb, vec3f(0.2126, 0.7152, 0.0722));
        return vec4f(vec3f(grey / 3.0), 1.0);
    }
    if group == 4u {
        let accent = vec3f(85.0, 170.0, 255.0) / 255.0;
        // Only the inside pixel takes the line. The frame edge isn't a BSP edge.
        let last = vec2i(textureDimensions(highlight)) - vec2i(1);
        let dx = vec2i(1, 0);
        let dy = vec2i(0, 1);
        if visible(max(p - dx, vec2i(0)), present) != 4u ||
           visible(max(p - dy, vec2i(0)), present) != 4u ||
           visible(min(p + dx, last), present) != 4u ||
           visible(min(p + dy, last), present) != 4u {
            return vec4f(accent, 1.0);
        }
        return vec4f(mix(textureLoad(highlight, p, 0).rgb, accent, 0.36), 1.0);
    }
    // Full colour also supplies the sky, including when only one group drew.
    return vec4f(textureLoad(full, p, 0).rgb, 1.0);
}

struct Pixel {
    @location(0) rgb: vec4f,
    @builtin(frag_depth) depth: f32,
}
@fragment fn fs(c: Corner) -> Pixel {
    let p = vec2i(c.at.xy);
    let group = visible(p, c.present);
    var z = textureLoad(full_z, p, 0);
    if group == 2u { z = textureLoad(faded_z, p, 0); }
    if group == 4u { z = textureLoad(highlight_z, p, 0); }
    return Pixel(colour(p, group, c.present), z);
}
";

fn source() -> String {
    format!("const SKY_DEPTH: f32 = {:?};\n{WGSL}", native_render::sky_draw::SKY_DEPTH)
}

fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("BSP mix"),
        source: wgpu::ShaderSource::Wgsl(source().into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("BSP mix"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(COLOUR_FORMAT.into())],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: native_render::frame_graph::targets::DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// One device's BSP compositor and its most recent picture.
#[derive(Default)]
pub struct Mixer {
    pipeline: Option<wgpu::RenderPipeline>,
    picture: Option<wgpu::Texture>,
    depth: Option<wgpu::Texture>,
}

impl Mixer {
    pub fn depth(&self) -> wgpu::Texture {
        self.depth.as_ref().expect("a mixed frame").clone()
    }

    /// At least one group must be present. Each needs its own scene targets
    /// at the same size, with the same projection. The next mix at that size
    /// reuses the returned texture.
    pub fn mix(
        &mut self,
        ctx: &gfx::GfxContext,
        full: Option<&HostedFrame>,
        faded: Option<&HostedFrame>,
        highlight: Option<&HostedFrame>,
    ) -> wgpu::Texture {
        let device = &ctx.device;
        let pipeline = self.pipeline.get_or_insert_with(|| pipeline(device));
        let first = full.or(faded).or(highlight).expect("a BSP group to draw");
        let size = first.colour.size();
        if self.picture.as_ref().is_none_or(|t| t.size() != size) {
            self.depth = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("BSP depth under editor overlays"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: native_render::frame_graph::targets::DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }));
            self.picture = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("BSP picture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: COLOUR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            }));
        }
        let picture = self.picture.as_ref().unwrap();
        let mut present = 0u32;
        let mut views = Vec::with_capacity(6);
        for (i, frame) in [full, faded, highlight].into_iter().enumerate() {
            if frame.is_some() {
                present |= 1 << i;
            }
            let frame = frame.unwrap_or(first);
            debug_assert_eq!(frame.size, first.size);
            views.push(frame.colour.create_view(&Default::default()));
            views.push(frame.depth.create_view(&wgpu::TextureViewDescriptor {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            }));
        }
        let entries: Vec<_> = views
            .iter()
            .enumerate()
            .map(|(i, view)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: wgpu::BindingResource::TextureView(view),
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("BSP pictures and depths"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let target = picture.create_view(&Default::default());
        let depth = self.depth.as_ref().expect("made with the picture").create_view(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("BSP mix"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            // A single full-screen triangle. Its instance number carries the
            // three presence bits without a uniform upload per picture.
            pass.draw(0..3, present..present + 1);
        }
        ctx.queue.submit([encoder.finish()]);
        picture.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::frame_graph::{FrameReport, targets::DEPTH_FORMAT};

    #[test]
    fn bsp_mix_shader_is_valid() {
        use wgpu::naga;
        let text = source();
        let module = naga::front::wgsl::parse_str(&text).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
    }

    /// A solid colour with a square in the depth buffer. The red square
    /// blocks part of the blue one. Green lies behind both, then the sky.
    #[test]
    fn bsp_mix_outlines_only_the_visible_side_and_leaves_sky_alone() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return eprintln!("SKIPPED (no GPU adapter, not a pass)") };
        let device = &ctx.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl("
                @vertex fn vs(@builtin(vertex_index) i: u32, @builtin(instance_index) z: u32) -> @builtin(position) vec4f {
                    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
                    return vec4f(p * 2.0 - 1.0, f32(z) / 4.0, 1.0);
                }
            ".into()),
        });
        let squares = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let size = (9, 9);
        let texture = |format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let square = |[r, g, b]: [f64; 3], z: u32, x, y, side| {
            let colour = texture(COLOUR_FORMAT);
            let depth = texture(DEPTH_FORMAT);
            let mut encoder = device.create_command_encoder(&Default::default());
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 0.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth.create_view(&Default::default()),
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                pass.set_pipeline(&squares);
                pass.set_scissor_rect(x, y, side, side);
                pass.draw(0..3, z..z + 1);
            }
            ctx.queue.submit([encoder.finish()]);
            HostedFrame {
                colour,
                depth,
                size,
                report: FrameReport {
                    id: Default::default(),
                    options: Default::default(),
                    stages: 0,
                    draws: 1,
                    render_passes: 2,
                    submits: 1,
                },
            }
        };
        let red = square([1.0, 0.0, 0.0], 1, 0, 2, 4);
        let green = square([0.0, 1.0, 0.0], 3, 1, 1, 7);
        let blue = square([0.0, 0.0, 1.0], 2, 2, 2, 5);
        let mut mixer = Mixer::default();
        let picture = mixer.mix(&ctx, Some(&red), Some(&green), Some(&blue));
        let pixels = gfx::readback::read_texture(&ctx, &picture, wgpu::TextureAspect::All, 4, size);
        let at = |x: usize, y: usize| [0, 1, 2, 3].map(|i| pixels[(9 * y + x) * 4 + i]);
        assert_eq!(at(3, 4), [255, 0, 0, 255], "foreground");
        assert_eq!(at(4, 4), [85, 170, 255, 255], "inside edge at the occlusion");
        assert_eq!(at(5, 4), [31, 61, 255, 255], "tinted interior");
        assert_eq!(at(6, 4), [85, 170, 255, 255], "outer silhouette");
        assert_eq!(at(7, 4), [61, 61, 61, 255], "distant BSP");
        assert_eq!(at(8, 4), [255, 0, 0, 255], "sky from the first group");
        let picture = mixer.mix(&ctx, None, Some(&green), None);
        let pixels = gfx::readback::read_texture(&ctx, &picture, wgpu::TextureAspect::All, 4, size);
        assert_eq!(&pixels[..4], &[0, 255, 0, 255], "sky stays bright without a full group");
        assert_eq!(&pixels[40..44], &[61, 61, 61, 255], "missing groups are ignored");
    }

    /// A picture whose pixels are what `body` says: WGSL that sets `rgb` and
    /// `z` from `at`, the pixel.
    fn picture(ctx: &gfx::GfxContext, size: (u32, u32), body: &str) -> HostedFrame {
        let device = &ctx.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(format!("
                @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
                    return vec4f(vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0, 0.0, 1.0);
                }}
                struct Pixel {{ @location(0) rgb: vec4f, @builtin(frag_depth) z: f32 }}
                @fragment fn fs(@builtin(position) place: vec4f) -> Pixel {{
                    let at = floor(place.xy);
                    var rgb = vec3f(0.0);
                    var z = 1.0;
                    {body}
                    return Pixel(vec4f(rgb, 1.0), z);
                }}
            ").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(COLOUR_FORMAT.into())],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let [colour, depth] = [COLOUR_FORMAT, DEPTH_FORMAT].map(|format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.create_view(&Default::default()),
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
                }),
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 0..1);
        }
        ctx.queue.submit([encoder.finish()]);
        let report = FrameReport { id: Default::default(), options: Default::default(), stages: 0, draws: 1, render_passes: 1, submits: 1 };
        HostedFrame { colour, depth, size, report }
    }

    /// Two BSPs have the same floor and the same wall over it, a little nearer
    /// in the faded one, by turns more and less, and an edge of the floor ends
    /// a row sooner in the current one. All of it is the current one's; what
    /// stands in front of it in the faded one still covers it, and what the
    /// faded one has alone is grey.
    #[test]
    fn a_surface_two_bsps_share_is_the_current_ones() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return eprintln!("SKIPPED (no GPU adapter, not a pass)") };
        // The wall in the upper half, and the floor toward the eye under it.
        let place = "z = select(0.5, 0.5 - 0.004 * (at.y - 15.0), at.y > 15.0);";
        let full = picture(&ctx, (32, 32), &format!(
            "{place} rgb = vec3f(1.0, 0.0, 0.0);
             if (at.y == 24.0 && at.x > 3.0 && at.x < 20.0) || at.x > 27.0 {{ z = 1.0; rgb = vec3f(0.0, 0.0, 1.0); }}"
        ));
        let faded = picture(&ctx, (32, 32), &format!(
            "{place} rgb = vec3f(0.0, 1.0, 0.0);
             z -= select(0.000005, 0.0008, at.y > 15.0) * ((at.x + at.y) % 3.0) / 2.0;
             if at.x > 7.0 && at.x < 12.0 && at.y > 3.0 && at.y < 8.0 {{ z = 0.49; }}"
        ));
        let mixed = Mixer::default().mix(&ctx, Some(&full), Some(&faded), None);
        let pixels = gfx::readback::read_texture(&ctx, &mixed, wgpu::TextureAspect::All, 4, (32, 32));
        for (i, pixel) in pixels.chunks_exact(4).enumerate() {
            let (x, y) = (i % 32, i / 32);
            let alone = x > 28 || (8..12).contains(&x) && (4..8).contains(&y);
            let want = if alone { [61, 61, 61, 255] } else { [255, 0, 0, 255] };
            assert_eq!(pixel, want, "at {x}, {y}");
        }
    }
}
