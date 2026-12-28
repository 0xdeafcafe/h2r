//! Pictures a page changes as it is looked at: one from a camera or a take,
//! and a character alone with nothing behind it, to lie over that. Each keeps
//! one texture on the GPU.

use std::sync::Arc;

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Acting, Ghost, Piece};

use crate::app::anim::PoseModel;
use crate::viewport::Gpu;

struct Held<K> {
    of: K,
    texture: wgpu::Texture,
    id: ExternalTextureId,
}

/// A picture that is written again when `K` says it is another.
pub(super) struct LivePicture<K>(Option<Held<K>>);

impl<K> Default for LivePicture<K> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: PartialEq> LivePicture<K> {
    pub(super) fn is(&self, of: &K) -> bool {
        self.0.as_ref().is_some_and(|h| h.of == *of)
    }

    pub(super) fn clear(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(held) = self.0.take() {
            let _ = gpu.renderer.unregister_external_texture(held.id);
        }
    }

    /// The picture, and its width over its height.
    pub(super) fn shown(&self) -> Option<(TextureId, f32)> {
        let held = self.0.as_ref()?;
        Some((held.id.texture_id(), held.texture.width() as f32 / held.texture.height().max(1) as f32))
    }

    /// Write `rgba`, `w` by `h`.
    pub(super) fn put(&mut self, gpu: &mut Gpu<'_>, of: K, [w, h]: [u32; 2], rgba: &[u8]) -> Option<()> {
        if w == 0 || h == 0 || rgba.len() < w as usize * h as usize * 4 {
            return None;
        }
        let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        match &mut self.0 {
            Some(held) if [held.texture.width(), held.texture.height()] == [w, h] => held.of = of,
            _ => {
                let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("live picture"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    // Dear ImGui takes texels as sRGB-encoded already.
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let id = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
                self.clear(gpu);
                self.0 = Some(Held { of, texture, id });
            }
        }
        let held = self.0.as_ref()?;
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &held.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            extent,
        );
        Some(())
    }
}

struct Stands {
    piece: Arc<Piece>,
    ghost: Ghost,
    id: ExternalTextureId,
    drawn: Option<u64>,
}

/// A character alone on a clear square picture.
#[derive(Default)]
pub(super) struct Alone(Option<Stands>);

impl Alone {
    /// The side of the picture, in pixels.
    pub(super) const SIDE: u32 = 1024;

    /// `model` as `camera` has it. It is drawn again when `mark` is another.
    pub(super) fn draw(&mut self, gpu: &mut Gpu<'_>, model: &PoseModel, mark: u64, camera: &Camera) -> Option<TextureId> {
        if self.0.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.piece, &model.piece)) {
            if let Some(was) = self.0.take() {
                let _ = gpu.renderer.unregister_external_texture(was.id);
            }
            let ghost = Ghost::new(gpu.device, gpu.queue, &[&*model.piece], [Self::SIDE; 2]);
            let id = gpu.renderer.register_external_texture(&ghost.texture().create_view(&Default::default())).ok()?;
            self.0 = Some(Stands { piece: model.piece.clone(), ghost, id, drawn: None });
        }
        let stands = self.0.as_mut()?;
        if stands.drawn != Some(mark) {
            let him = Acting { piece: 0, nodes: model.nodes.clone(), sphere: model.sphere };
            stands.ghost.render_acting(gpu.device, gpu.queue, &[him], camera);
            stands.drawn = Some(mark);
        }
        Some(stands.id.texture_id())
    }
}
