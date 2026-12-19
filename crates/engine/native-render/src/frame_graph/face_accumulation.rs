//! The accumulation target (`Game(1)`, texaccum) a probe face's world
//! reads: one texel, the mean of the game view's own window of the
//! view's target.
//!
//! A world material that reads the accumulation (`MaterialProgram::
//! needs_texaccum`; Halo 1's converted `senv` among them) takes its
//! albedo from the texel under its fragment, which the view's layer 1
//! wrote for the view's own pixels. A probe face (`probe::cube_faces`)
//! draws no layer 1 and its pixels are not the view's: there the view's
//! target held another place's albedo, and in a split view, whose layer 1
//! clears the whole target and draws its own window, nothing (a black
//! world). The face reads this texel instead: the world in the probe is
//! its lighting times the view's average albedo
//! (docs/engine/native-render/h1-live-reflections.md, "The probe on a
//! Halo 1 level").

use std::sync::Mutex;

use super::targets::Target;

/// The mean of 16 by 16 texels spread evenly over the window.
const WGSL: &str = "
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> window: vec4<u32>;

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment fn fs() -> @location(0) vec4<f32> {
    let grid = 16u;
    var sum = vec4<f32>(0.0);
    for (var j = 0u; j < grid; j++) {
        for (var i = 0u; i < grid; i++) {
            let at = window.xy + (vec2<u32>(i, j) * 2u + 1u) * window.zw / (2u * grid);
            sum += textureLoad(source, at, 0);
        }
    }
    return sum / f32(grid * grid);
}
";

/// Each device's pipeline by format, and its one-texel target.
type Held = Vec<(wgpu::Device, wgpu::TextureFormat, wgpu::RenderPipeline, Target)>;
static HELD: Mutex<Held> = Mutex::new(Vec::new());

fn held(device: &wgpu::Device, format: wgpu::TextureFormat) -> (wgpu::RenderPipeline, Target) {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((.., p, t)) = held.iter().find(|(d, f, ..)| d == device && *f == format) {
        return (p.clone(), t.clone());
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("face accumulation"),
        source: wgpu::ShaderSource::Wgsl(WGSL.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("face accumulation"),
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let target = Target::new(device, "face accumulation", (1, 1), format, 1);
    held.push((device.clone(), format, pipeline.clone(), target.clone()));
    (pipeline, target)
}

/// Records the mean of `source`'s `window` (its texels; the whole level
/// for `None`) into the one-texel target, and returns that target as the
/// level a probe face's stages sample in `source`'s place.
pub(super) fn encode(
    device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, source: &Target, window: Option<gfx::ScissorRect>,
) -> gfx::external::SampledLevel {
    use wgpu::util::DeviceExt;
    let (pipeline, target) = held(device, source.format);
    let rect = match window {
        Some(w) => [w.x, w.y, w.width.max(1), w.height.max(1)],
        None => [0, 0, source.size.0.max(1), source.size.1.max(1)],
    };
    let words: Vec<u8> = rect.iter().flat_map(|w| w.to_le_bytes()).collect();
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("face accumulation window"),
        contents: &words,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("face accumulation"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&source.view) },
            wgpu::BindGroupEntry { binding: 1, resource: uniform.as_entire_binding() },
        ],
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("face accumulation"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            timestamp_writes: gfx::timing::pass_stamps("face accumulation").render(),
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
    gfx::external::SampledLevel { view: target.view.clone(), layers: target.layers.clone(), size: target.size }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texel is the mean of the window only: a split view's window
    /// is averaged, and what the other views' pixels hold is left out.
    #[test]
    fn the_texel_is_the_mean_of_the_views_window() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let (w, h) = (64u32, 32u32);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let source = Target::new(&ctx.device, "source", (w, h), format, 1);
        // Left half black, right half: red in its top rows, blue below.
        let mut texels = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in w / 2..w {
                let i = ((y * w + x) * 4) as usize;
                texels[i..i + 4].copy_from_slice(if y < h / 2 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
            }
        }
        ctx.queue.write_texture(
            source.texture.as_image_copy(),
            &texels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        let right = gfx::ScissorRect { x: w / 2, y: 0, width: w / 2, height: h };
        encode(&ctx.device, &mut encoder, &source, Some(right));
        ctx.queue.submit([encoder.finish()]);
        let (_, target) = held(&ctx.device, format);
        let p = gfx::readback::read_texture(&ctx, &target.texture, wgpu::TextureAspect::All, 4, (1, 1));
        let near = |a: u8, b: u8| a.abs_diff(b) <= 2;
        assert!(near(p[0], 128) && near(p[1], 0) && near(p[2], 128) && near(p[3], 255), "{p:?}");

        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encode(&ctx.device, &mut encoder, &source, None);
        ctx.queue.submit([encoder.finish()]);
        let p = gfx::readback::read_texture(&ctx, &target.texture, wgpu::TextureAspect::All, 4, (1, 1));
        assert!(near(p[0], 64) && near(p[2], 64) && near(p[3], 128), "the whole level: {p:?}");
    }
}
