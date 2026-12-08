//! A light stage image held for the resolver's lazy binds: nothing the CPU
//! keeps but how to decode it again (docs/engine/native-render/lighting/native-lights.md,
//! "Stage textures"), and the texture once a bind uploads it, as
//! `native_render::light_models::DeviceBuffer` holds a section's bytes. On
//! unified memory the device's texture is the process's too, and a map's
//! stage images are about 140 MiB of RGBA8 levels, most never sampled by a
//! light the map draws: a CPU copy kept for a bind that may never come
//! (or kept after it) is waste.

use std::sync::{Arc, Mutex};

use native_render::gpu::Image;

use crate::native_map::NativeMap;

/// Stage images by (stage, bitmap, image) since palettes are per stage.
pub type StageImages = std::collections::HashMap<(usize, map::TagId, u32), StageImage>;

/// Decodes one stage image again, as the load did.
pub type Decode = Arc<dyn Fn() -> Option<Image> + Send + Sync>;

/// The map file a load's stage images decode again from, opened by the
/// first decode and shared by every image of the load
/// (`crate::native_map::open`, so a live edit's raw overlay is served as it
/// is for the load).
pub struct Reader {
    name: String,
    open: Mutex<Option<(NativeMap, assets::ResourceFiles)>>,
}

impl Reader {
    pub fn new(name: &str) -> Arc<Self> {
        Arc::new(Self { name: name.to_string(), open: Mutex::new(None) })
    }

    /// The decode of image `image` of `bitmap` as stage `stage` samples it
    /// through `palette` (`crate::native_world_glue::light_image`).
    pub fn decode(self: &Arc<Self>, bitmap: map::TagId, image: u32, stage: usize, palette: Option<Vec<u32>>) -> Decode {
        let reader = Arc::clone(self);
        Arc::new(move || {
            let mut open = reader.open.lock().unwrap_or_else(|e| e.into_inner());
            if open.is_none() {
                *open = Some(crate::native_map::open(&reader.name).ok()?);
            }
            let (map, files) = open.as_mut()?;
            crate::native_world_glue::light_image(map, files, bitmap, image as usize, stage, &palette).map(|(i, _)| i)
        })
    }
}

/// One stage image: [`Self::new`] holds its pixels, [`Self::lazy`] only
/// how to decode them; [`Self::view`] uploads them and the pixels go.
pub struct StageImage {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// Decoded, not yet uploaded.
    pixels: Option<Image>,
    /// Decodes the image again, for the first upload and for a bind the
    /// uploaded textures do not answer (another bias, another device).
    source: Option<Decode>,
    /// The device `views` belong to, and the texture per signed-channel
    /// bias it was made with.
    device: Option<wgpu::Device>,
    views: Vec<([bool; 4], wgpu::TextureView)>,
}

impl StageImage {
    pub fn new(image: Image) -> Self {
        Self { held: Mutex::new(Held { pixels: Some(image), ..Held::default() }) }
    }

    /// An image held as its decode alone: no pixels until a bind uploads it.
    pub fn lazy(source: Decode) -> Self {
        Self { held: Mutex::new(Held { source: Some(source), ..Held::default() }) }
    }

    /// Whether the pixels are held (nothing has uploaded them, and the
    /// image was not made [`Self::lazy`]).
    pub fn holds_pixels(&self) -> bool {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).pixels.is_some()
    }

    /// The texture of the image with its `signed` channels biased
    /// (`native_render::program::bias_signed`), uploaded the first time and
    /// shared after. The upload takes the pixels (or decodes them, for a
    /// lazy image), so a second bias or another device decodes again; an
    /// image with no decode logs the gap and gives `None`.
    pub fn view(&self, device: &wgpu::Device, queue: &wgpu::Queue, signed: [bool; 4]) -> Option<wgpu::TextureView> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if held.device.as_ref().is_some_and(|owner| owner != device) {
            if held.source.is_none() {
                return logging::gap!(None, "a light stage image was uploaded to another device and its pixels went with it");
            }
            held.device = None;
            held.views.clear();
        }
        if let Some((_, view)) = held.views.iter().find(|(s, _)| *s == signed) {
            return Some(view.clone());
        }
        let image = match held.pixels.take() {
            Some(image) => Some(image),
            None => held.source.as_ref().and_then(|decode| decode()),
        };
        let Some(mut biased) = image else {
            return logging::gap!(None, "a light stage image was uploaded with another signed-channel bias ({signed:?}), or does not decode again, and its pixels went with it");
        };
        native_render::program::bias_signed(&mut biased, signed);
        let view = native_render::gpu::texture(device, queue, &biased, "native light stage");
        drop(biased);
        held.device = Some(device.clone());
        held.views.push((signed, view.clone()));
        Some(view)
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

    /// A lazy image holds no pixels at all, decodes at its first bind, and
    /// again for a second bias: one texture per bias.
    #[test]
    fn a_lazy_stage_image_decodes_at_its_bind_and_keeps_no_pixels() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let decodes = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&decodes);
        let stage = StageImage::lazy(Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
            Some(Image::from_rgba(2, 2, vec![7; 16], Vec::new()))
        }));
        assert!(!stage.holds_pixels());
        assert_eq!(decodes.load(Ordering::Relaxed), 0, "nothing decoded before a bind");
        let first = stage.view(&ctx.device, &ctx.queue, [false; 4]).unwrap();
        let again = stage.view(&ctx.device, &ctx.queue, [false; 4]).unwrap();
        assert_eq!(first.texture(), again.texture());
        assert_eq!(decodes.load(Ordering::Relaxed), 1);
        assert!(!stage.holds_pixels());
        stage.view(&ctx.device, &ctx.queue, [true, false, false, false]).unwrap();
        assert_eq!(decodes.load(Ordering::Relaxed), 2, "another bias decodes again");
    }
}
