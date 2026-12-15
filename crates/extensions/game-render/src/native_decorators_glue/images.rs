//! The decorators' stage images: uploaded at the load, with every bias the
//! level's looks read, and held as the texture alone after
//! (docs/engine/native-render/objects/native-decorators.md, "Rules and
//! limits"), as `native_lights_glue::stage_image::StageImage` holds a
//! light stage's. On unified memory the device's texture is the
//! process's too, so a decoded copy kept past its upload is waste. The
//! textures are shared between materials by (bitmap, image, signed channels).

use std::collections::HashMap;
use std::sync::Mutex;

use map::TagId;
use native_render::gpu::Image;

use crate::native_world_glue::StageImages;

type Key = (TagId, u32, [bool; 4]);

/// The load's decoded images and the textures made from them.
#[derive(Default)]
pub struct DecoratorImages {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// Decoded images not yet uploaded.
    pixels: StageImages,
    /// The device `views` belong to.
    device: Option<wgpu::Device>,
    views: HashMap<Key, wgpu::TextureView>,
}

impl DecoratorImages {
    pub fn new(pixels: StageImages) -> Self {
        Self { held: Mutex::new(Held { pixels, ..Held::default() }) }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a material can sample the image: its pixels or a texture
    /// of it are held.
    pub fn has(&self, bitmap: TagId, image: u32) -> bool {
        let held = self.held();
        held.pixels.contains_key(&(bitmap, image)) || held.views.keys().any(|k| k.0 == bitmap && k.1 == image)
    }

    /// Whether the pixels of the image are still held (nothing has
    /// uploaded them).
    #[cfg(test)]
    pub fn holds_pixels(&self, bitmap: TagId, image: u32) -> bool {
        self.held().pixels.contains_key(&(bitmap, image))
    }

    /// The texture of the image with its `signed` channels biased
    /// (`native_render::program::bias_signed`): the shared one when made,
    /// else made from `edited` (a live edit's pixels) or the load's, which
    /// the upload takes. A second bias or another device after the pixels
    /// went finds none: it logs the gap and gives `None`.
    pub fn view(
        &self, device: &wgpu::Device, queue: &wgpu::Queue, bitmap: TagId, image: u32, signed: [bool; 4],
        edited: Option<&Image>,
    ) -> Option<wgpu::TextureView> {
        let mut held = self.held();
        if let Some(owner) = &held.device
            && owner != device
        {
            return logging::gap!(None, "a decorator image was uploaded to another device and its pixels went with it");
        }
        if let Some(view) = held.views.get(&(bitmap, image, signed)) {
            return Some(view.clone());
        }
        let key = (bitmap, image);
        let source = match edited {
            Some(edited) => Some(edited.clone()),
            None => held.pixels.get(&key).cloned(),
        };
        let Some(mut biased) = source else {
            return logging::gap!(None, "a decorator image was uploaded with another signed-channel bias ({signed:?}) and its pixels went with it");
        };
        native_render::program::bias_signed(&mut biased, signed);
        let view = native_render::gpu::texture(device, queue, &biased, "native decorator stage");
        drop(biased);
        // The upload takes the load's pixels: a live edit's replace them.
        held.pixels.remove(&key);
        held.device = Some(device.clone());
        held.views.insert((bitmap, image, signed), view.clone());
        Some(view)
    }

    /// A live edit decoded the image again: the textures made from the
    /// old pixels go, so a material made later uploads the edited ones.
    pub fn replace(&self, bitmap: TagId, image: u32) {
        let mut held = self.held();
        held.pixels.remove(&(bitmap, image));
        held.views.retain(|k, _| !(k.0 == bitmap && k.1 == image));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BITMAP: TagId = TagId(0x1234_0001);

    fn images() -> DecoratorImages {
        let mut pixels = StageImages::new();
        pixels.insert((BITMAP, 0), Image::from_rgba(2, 2, vec![7; 16], Vec::new()));
        DecoratorImages::new(pixels)
    }

    /// The upload takes the pixels: the device's texture is the only copy,
    /// and the same texture answers the next ask.
    #[test]
    fn an_uploaded_decorator_image_keeps_no_pixels() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let images = images();
        assert!(images.holds_pixels(BITMAP, 0));
        let first = images.view(&ctx.device, &ctx.queue, BITMAP, 0, [false; 4], None).unwrap();
        assert!(!images.holds_pixels(BITMAP, 0), "the pixels stayed after the upload");
        assert!(images.has(BITMAP, 0));
        let again = images.view(&ctx.device, &ctx.queue, BITMAP, 0, [false; 4], None).unwrap();
        assert_eq!(first.texture(), again.texture(), "the one texture, not a new upload");
    }

    /// An edited image uploads after the load's went, from its own pixels.
    #[test]
    fn an_edited_decorator_image_still_uploads() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let images = images();
        let first = images.view(&ctx.device, &ctx.queue, BITMAP, 0, [false; 4], None).unwrap();
        let edited = Image::from_rgba(4, 4, vec![9; 64], Vec::new());
        images.replace(BITMAP, 0);
        let after = images.view(&ctx.device, &ctx.queue, BITMAP, 0, [false; 4], Some(&edited)).unwrap();
        assert_ne!(first.texture(), after.texture());
        assert_eq!(after.texture().width(), 4);
        assert!(!images.holds_pixels(BITMAP, 0));
    }

    /// The load's warm uploads the pixels a look's bias asks for: no
    /// pixels are held after it, and a material's upload takes its
    /// texture without decoding.
    #[test]
    fn a_warmed_decorator_image_holds_no_pixels_and_uploads_nothing() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let images = images();
        let warm = images.view(&ctx.device, &ctx.queue, BITMAP, 0, [false; 4], None).unwrap();
        assert!(!images.holds_pixels(BITMAP, 0), "the warm left the pixels held");
        assert!(images.has(BITMAP, 0));
        let again = images.view(&ctx.device, &ctx.queue, BITMAP, 0, [false; 4], None).unwrap();
        assert_eq!(warm.texture(), again.texture(), "the one texture, made at the load");
    }
}
