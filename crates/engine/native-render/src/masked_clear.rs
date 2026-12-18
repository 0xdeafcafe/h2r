//! A clear of some of a colour target's channels (D3D `Clear` with
//! `D3DCLEAR_TARGET_R`, `_G`, `_B`, `_A`, `0x10` to `0x80`, not all four),
//! which a render pass's load cannot make: one triangle over the whole
//! bound colour whose blend writes the blend constant into the named
//! channels only. The ocean's alpha clear (`0x0003c515`, D3D `0x80`) is
//! one. The frame graph draws a `gfx::Clear` whose `color_mask` names a
//! subset through [`encode`]; [`MaskedClear`] is the same as a stage.

use std::sync::Mutex;

use gfx::external::ExternalAttachments;

use crate::program::ViewInputs;
use crate::stage::{Stage, StageWork};

/// The channels of D3D clear flags `flags` (`0x10` red to `0x80` alpha).
pub fn channels(flags: u32) -> wgpu::ColorWrites {
    let mut out = wgpu::ColorWrites::empty();
    for (bit, c) in [(0x10, wgpu::ColorWrites::RED), (0x20, wgpu::ColorWrites::GREEN), (0x40, wgpu::ColorWrites::BLUE), (0x80, wgpu::ColorWrites::ALPHA)] {
        if flags & bit != 0 {
            out |= c;
        }
    }
    out
}

/// The clear as a stage on the bound colour.
pub struct MaskedClear {
    pub channels: wgpu::ColorWrites,
    pub colour: [f32; 4],
}

const WGSL: &str = "
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0);
}
";

/// Each device's pipelines, by colour format and channels.
type Pipelines = Vec<(wgpu::Device, wgpu::TextureFormat, wgpu::ColorWrites, wgpu::RenderPipeline)>;
static PIPELINES: Mutex<Pipelines> = Mutex::new(Vec::new());

fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat, channels: wgpu::ColorWrites) -> wgpu::RenderPipeline {
    let mut held = PIPELINES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((.., p)) = held.iter().find(|(d, f, c, _)| d == device && *f == format && *c == channels) {
        return p.clone();
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("masked clear"),
        source: wgpu::ShaderSource::Wgsl(WGSL.into()),
    });
    // The constant times one, the target's texel times zero.
    let constant = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Constant,
        dst_factor: wgpu::BlendFactor::Zero,
        operation: wgpu::BlendOperation::Add,
    };
    let p = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("masked clear"),
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState { color: constant, alpha: constant }),
                write_mask: channels,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    held.push((device.clone(), format, channels, p.clone()));
    p
}

/// The clear recorded on `encoder` over all of `view`: one pass that loads
/// the colour and writes `colour` into `channels`, inside `window` when
/// a split view's (`ExternalAttachments::window`).
pub fn encode(
    device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, format: wgpu::TextureFormat,
    channels: wgpu::ColorWrites, colour: [f32; 4], window: Option<gfx::ScissorRect>,
) {
    let [r, g, b, a] = colour;
    let constant = wgpu::Color { r: r.into(), g: g.into(), b: b.into(), a: a.into() };
    let pipeline = pipeline(device, format, channels);
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("masked clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })],
        timestamp_writes: gfx::timing::pass_stamps("masked clear").render(),
        ..Default::default()
    });
    gfx::external::clip_to_window(&mut pass, window);
    pass.set_pipeline(&pipeline);
    pass.set_blend_constant(constant);
    pass.draw(0..3, 0..1);
}

impl Stage for MaskedClear {
    fn name(&self) -> &'static str {
        "masked clear"
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let (device, color, format) = (t.device.clone(), t.color.clone(), t.color_format);
        let (channels, colour) = (self.channels, self.colour);
        let window = t.window;
        StageWork::Encoded(gfx::external::ExternalEncoded {
            ranges: 1,
            draws: 1,
            passes: 1,
            commands: Box::new(move |encoder| encode(&device, encoder, &color, format, channels, colour, window)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_d3d_channel_bits_name_their_channels() {
        assert_eq!(channels(0x80), wgpu::ColorWrites::ALPHA);
        assert_eq!(channels(0x30), wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN);
        assert_eq!(channels(0xf0), wgpu::ColorWrites::ALL);
        assert_eq!(channels(0x03), wgpu::ColorWrites::empty());
    }

    /// A split view's clear writes its own window only: the other view's
    /// pixels keep what they hold.
    #[test]
    fn a_split_views_clear_stays_in_its_window() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let (w, h) = (8, 8);
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        }));
        let top = gfx::ScissorRect { x: 0, y: 0, width: w, height: h / 2 };
        encode(&ctx.device, &mut encoder, &view, wgpu::TextureFormat::Rgba8Unorm, wgpu::ColorWrites::RED, [1.0, 0.0, 0.0, 1.0], Some(top));
        ctx.queue.submit([encoder.finish()]);
        let pixels = gfx::readback::read_texture(&ctx, &texture, wgpu::TextureAspect::All, 4, (w, h));
        for (i, p) in pixels.chunks_exact(4).enumerate() {
            let red = if (i as u32) / w < h / 2 { 255 } else { 0 };
            assert_eq!(p[0], red, "pixel {i}");
        }
    }
}
