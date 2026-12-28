//! The picture of the game that plays in the page
//! (docs/apps/studio-web/web-play.md, "The picture"): the host hands over the
//! newest frame its worker drew, and it is copied, on the GPU, into a texture
//! the interface shows.

use dear_imgui_wgpu::ExternalTextureId;
use timeline::host_clock::Instant;

use super::page;
use crate::play::game::Picture;
use crate::viewport::Gpu;

#[derive(Default)]
pub(super) struct GamePicture {
    shown: Option<Shown>,
    /// The pictures that came since `since`.
    came: u32,
    since: Option<Instant>,
    fps: f32,
}

struct Shown {
    texture: wgpu::Texture,
    id: ExternalTextureId,
}

impl GamePicture {
    /// Take the newest frame, and let go of the texture when no game `shows`.
    pub(super) fn follow(&mut self, gpu: &mut Gpu<'_>, shows: bool) -> Option<Picture> {
        // Asked for before the game is known to run: a frame that is not
        // taken would hold one of the game's.
        let frame = page::game_frame();
        if !shows {
            if let Some(frame) = frame {
                frame.close();
            }
            if let Some(shown) = self.shown.take() {
                let _ = gpu.renderer.unregister_external_texture(shown.id);
            }
            *self = Self::default();
            return None;
        }
        if let Some(frame) = frame {
            self.count();
            self.copy(gpu, &frame);
            frame.close();
        }
        self.shown.as_ref().map(|shown| Picture { texture: shown.id.texture_id(), fps: self.fps })
    }

    fn count(&mut self) {
        let now = Instant::now();
        let since = *self.since.get_or_insert(now);
        self.came += 1;
        let took = now.duration_since(since).as_secs_f32();
        if took >= 1.0 {
            self.fps = self.came as f32 / took;
            (self.came, self.since) = (0, Some(now));
        }
    }

    fn copy(&mut self, gpu: &mut Gpu<'_>, frame: &web_sys::ImageBitmap) {
        let size = wgpu::Extent3d { width: frame.width(), height: frame.height(), depth_or_array_layers: 1 };
        if size.width == 0 || size.height == 0 {
            return;
        }
        if self.shown.as_ref().is_none_or(|shown| shown.texture.size() != size) {
            self.make(gpu, size);
        }
        let Some(shown) = &self.shown else { return };
        gpu.queue.copy_external_image_to_texture(
            &wgpu::CopyExternalImageSourceInfo {
                source: wgpu::ExternalImageSource::ImageBitmap(frame.clone()),
                origin: wgpu::Origin2d::ZERO,
                flip_y: false,
            },
            wgpu::CopyExternalImageDestInfo {
                texture: &shown.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
                color_space: wgpu::PredefinedColorSpace::Srgb,
                premultiplied_alpha: false,
            },
            size,
        );
    }

    /// A texture of the frame's size: the picture was resized, or is the first.
    fn make(&mut self, gpu: &mut Gpu<'_>, size: wgpu::Extent3d) {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("the game's picture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // As the interface shows every picture: the encoded values as they
            // are (`scenario_edit::render::Viewport::ui_view`).
            format: wgpu::TextureFormat::Rgba8Unorm,
            // The browser draws into what it copies to.
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let kept = self.shown.take().map(|shown| shown.id);
        let updated = kept.filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
        let id = updated.or_else(|| gpu.renderer.register_external_texture(&view).ok());
        self.shown = id.map(|id| Shown { texture, id });
    }
}
