//! The drawn colour with its alpha 1, in a texture of our own: the
//! materials leave data in the target's alpha, and a reader blends what it
//! is given. The two eyes of a headset lie in it side by side.

/// The format of the renderer's colour and of the picture.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

const WGSL: &str = "
@group(0) @binding(0) var drawn: texture_2d<f32>;
struct Corner { @builtin(position) at: vec4<f32>, @location(0) part: vec2<f32> }
@vertex fn vs(@builtin(vertex_index) i: u32) -> Corner {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Corner(vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0), vec2<f32>(p.x, 1.0 - p.y));
}
@fragment fn fs(c: Corner) -> @location(0) vec4<f32> {
    let texel = c.part * vec2<f32>(textureDimensions(drawn));
    return vec4<f32>(textureLoad(drawn, vec2<i32>(texel), 0).rgb, 1.0);
}
";

/// Writes a picture's colours, pixel for pixel, and the alpha 1 with them.
pub struct Opaque {
    pipeline: wgpu::RenderPipeline,
    /// The newest picture, drawn over by the next of its size.
    picture: Option<(wgpu::Texture, (u32, u32))>,
}

impl Opaque {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("level picture"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("level picture"),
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
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            picture: None,
        }
    }

    /// `drawn`, side by side from the left, made opaque. Their size as one.
    pub fn take(
        &mut self,
        ctx: &gfx::GfxContext,
        drawn: &[&wgpu::Texture],
    ) -> (wgpu::Texture, (u32, u32)) {
        let device = &ctx.device;
        let across = drawn.iter().map(|d| d.width()).sum::<u32>().max(1);
        let size = (across, drawn.iter().map(|d| d.height()).max().unwrap_or(1));
        let picture = match &self.picture {
            Some((picture, held)) if *held == size => picture.clone(),
            _ => {
                let picture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("level picture"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    // Studio shows it as it is, on the device it was drawn with.
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                self.picture = Some((picture.clone(), size));
                picture
            }
        };
        let bindings: Vec<_> = drawn
            .iter()
            .map(|drawn| {
                let source = drawn.create_view(&Default::default());
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("level picture"),
                    layout: &self.pipeline.get_bind_group_layout(0),
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&source),
                    }],
                });
                (group, drawn.width(), drawn.height())
            })
            .collect();
        let target = picture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("level picture"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("level picture"),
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
            pass.set_pipeline(&self.pipeline);
            let mut left = 0;
            for (group, width, height) in &bindings {
                pass.set_viewport(left as f32, 0.0, *width as f32, *height as f32, 0.0, 1.0);
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
                left += width;
            }
        }
        ctx.queue.submit([encoder.finish()]);
        (picture, size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every colour comes through as it was drawn, whatever was in the
    /// alpha beside it, and in its own place.
    #[test]
    fn a_picture_keeps_its_colours_and_none_of_its_alpha() {
        let ctx = match gfx::GfxContext::headless() {
            Ok(ctx) => ctx,
            Err(why) => return eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}"),
        };
        let size = (64, 4);
        let extent = wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        };
        let drawn = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // Every value of a channel, and every value of the alpha.
        let pixels: Vec<u8> = (0..=255u8)
            .flat_map(|i| [i, 255 - i, i.wrapping_mul(7), i.wrapping_mul(3)])
            .collect();
        ctx.queue.write_texture(
            drawn.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.0 * 4),
                rows_per_image: Some(size.1),
            },
            extent,
        );
        let mut opaque = Opaque::new(&ctx.device);
        let (picture, whole) = opaque.take(&ctx, &[&drawn]);
        assert_eq!(whole, size);
        let read = gfx::readback::read_texture(&ctx, &picture, wgpu::TextureAspect::All, 4, size);
        let expected: Vec<u8> = pixels
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        assert_eq!(read, expected);
        // The next picture of the size is drawn over it.
        assert_eq!(opaque.take(&ctx, &[&drawn]), (picture, size));

        // Two eyes: the left half and the right half are each the whole.
        let (both, across) = opaque.take(&ctx, &[&drawn, &drawn]);
        assert_eq!(across, (128, 4));
        let read = gfx::readback::read_texture(&ctx, &both, wgpu::TextureAspect::All, 4, across);
        for (n, row) in read.chunks_exact(128 * 4).enumerate() {
            let one = &expected[n * 64 * 4..(n + 1) * 64 * 4];
            assert!(row[..64 * 4] == *one && row[64 * 4..] == *one, "row {n}");
        }
    }
}
