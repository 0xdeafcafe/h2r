//! A light stage image held for the resolver's lazy binds: its pixels until
//! the first upload, the texture alone after (docs/engine/native-render/lighting/native-lights.md,
//! "Stage textures"), as `native_render::light_models::DeviceBuffer` holds a
//! section's bytes. On unified memory the device's texture is the process's
//! too, and a map's stage images are about 140 MiB of RGBA8 levels.

use std::sync::Mutex;

use native_render::gpu::Image;

/// Stage images by (stage, bitmap, image) since palettes are per stage.
pub type StageImages = std::collections::HashMap<(usize, map::TagId, u32), StageImage>;

/// One stage image: [`Self::new`] holds its pixels; [`Self::view`] uploads
/// them and the pixels go.
pub struct StageImage {
    held: Mutex<Held>,
}

enum Held {
    Pixels(Image),
    /// The texture per signed-channel bias it was made with, and the device.
    Uploaded(wgpu::Device, Vec<([bool; 4], wgpu::TextureView)>),
}

impl StageImage {
    pub fn new(image: Image) -> Self {
        Self { held: Mutex::new(Held::Pixels(image)) }
    }

    /// Whether the pixels are still held (nothing has uploaded them).
    pub fn holds_pixels(&self) -> bool {
        matches!(*self.held.lock().unwrap_or_else(|e| e.into_inner()), Held::Pixels(_))
    }

    /// The texture of the image with its `signed` channels biased
    /// (`native_render::program::bias_signed`), uploaded the first time and
    /// shared after. The first upload takes the pixels, so a second bias or
    /// another device finds none: it logs the gap and gives `None`.
    pub fn view(&self, device: &wgpu::Device, queue: &wgpu::Queue, signed: [bool; 4]) -> Option<wgpu::TextureView> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        match &mut *held {
            Held::Uploaded(owner, views) => {
                if owner != device {
                    return logging::gap!(None, "a light stage image was uploaded to another device and its pixels went with it");
                }
                match views.iter().find(|(s, _)| *s == signed) {
                    Some((_, view)) => Some(view.clone()),
                    None => logging::gap!(None, "a light stage image was uploaded with another signed-channel bias ({signed:?}) and its pixels went with it"),
                }
            }
            Held::Pixels(image) => {
                let mut biased = image.clone();
                native_render::program::bias_signed(&mut biased, signed);
                let view = native_render::gpu::texture(device, queue, &biased, "native light stage");
                drop(biased);
                *held = Held::Uploaded(device.clone(), vec![(signed, view.clone())]);
                Some(view)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The upload takes the pixels: the device's texture is the only copy,
    /// and the same view answers the next ask.
    #[test]
    fn an_uploaded_stage_image_keeps_no_pixels() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let image = Image::from_rgba(2, 2, vec![7; 16], Vec::new());
        let stage = StageImage::new(image);
        assert!(stage.holds_pixels());
        let first = stage.view(&ctx.device, &ctx.queue, [false; 4]).unwrap();
        assert!(!stage.holds_pixels(), "the pixels stayed after the upload");
        let again = stage.view(&ctx.device, &ctx.queue, [false; 4]).unwrap();
        assert_eq!(first.texture(), again.texture(), "the one texture, not a new upload");
    }
}
