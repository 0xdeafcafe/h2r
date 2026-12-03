//! The HUD layer's target (docs/extensions/game/vr-head-look.md, "HUD in
//! the headset"): one mono RGBA8 texture the HUD's panels are drawn into in
//! a layered immersive frame, instead of onto each eye's plane. The overlay
//! stage draws into it on the first eye's walk ([`crate::immersive::hud_layer_eye`]);
//! the walk clears it first ([`clear`]) and the renderer reads it back
//! beside the eyes ([`crate::renderer::Renderer::read_eyes_async`]).
//!
//! Its pixels are what the overlay blends make over a transparent black
//! clear, with the alpha channel written as coverage (the colour is
//! premultiplied by it; `ui_gpu::OverlayGpu::set_coverage_alpha`).

use std::sync::Mutex;

/// The target's size: the 640 x 480 canvas at 2x.
pub const SIZE: (u32, u32) = (1280, 960);

/// The target's format: the eye targets' own, so the overlay's programs
/// write the same values here as onto an eye.
pub const FORMAT: wgpu::TextureFormat = crate::frame_graph::targets::COLOUR_FORMAT;

struct Held {
    device: wgpu::Device,
    texture: wgpu::Texture,
}

static TARGET: Mutex<Option<Held>> = Mutex::new(None);

/// The target on `device`, made the first time and when the device changes.
pub fn texture(device: &wgpu::Device) -> wgpu::Texture {
    let mut held = TARGET.lock().unwrap_or_else(|e| e.into_inner());
    if held.as_ref().is_none_or(|h| h.device != *device) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hud layer"),
            size: wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        *held = Some(Held { device: device.clone(), texture });
    }
    held.as_ref().expect("just made").texture.clone()
}

/// The target's view on `device`.
pub fn view(device: &wgpu::Device) -> wgpu::TextureView {
    texture(device).create_view(&Default::default())
}

/// Clears the target to transparent black and submits, ahead of the walk's
/// own submissions.
pub fn clear(device: &wgpu::Device, queue: &wgpu::Queue) {
    let view = view(device);
    let mut encoder = device.create_command_encoder(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("hud layer clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
    queue.submit([encoder.finish()]);
}
