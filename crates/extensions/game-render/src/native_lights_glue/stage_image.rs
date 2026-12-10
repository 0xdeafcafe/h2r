//! A light stage image held for the resolver's lazy binds: its pixels and
//! how to decode it again until the load uploads it (the load screen up),
//! then the texture alone (docs/engine/native-render/lighting/native-lights.md,
//! "Stage textures"), as `native_render::light_models::DeviceBuffer` holds
//! a section's bytes. On unified memory the device's texture is the
//! process's too, and a map's stage images are over a hundred MiB of RGBA8
//! levels: a CPU copy kept after the upload, or for a bind that never
//! comes, is waste. The world set is warmed at the load, an image a later
//! bind alone reaches (the model set's, whose objects spawn as the game
//! runs) decodes then, once, by design and without a warning; an image the
//! load held and did not warm (another bias) says so.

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

/// One stage image: [`Self::held`] holds its pixels and its decode,
/// [`Self::lazy`] only the decode; [`Self::warm`] uploads during the load
/// and the pixels go, [`Self::view`] is what a bind asks.
pub struct StageImage {
    /// Names the image in the fallback's log ("stage {n} bitmap {id}
    /// image {i}").
    name: String,
    /// Held as its decode alone ([`Self::lazy`]): its first bind is its
    /// design, not a missed warm.
    lazy: bool,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// Decoded, not yet uploaded.
    pixels: Option<Image>,
    /// Decodes the image again, for a bind the load did not warm (another
    /// bias, another device, an image only a bind reaches).
    source: Option<Decode>,
    /// The device `views` belong to, and the texture per signed-channel
    /// bias it was made with.
    device: Option<wgpu::Device>,
    views: Vec<([bool; 4], wgpu::TextureView)>,
}

impl StageImage {
    pub fn new(image: Image) -> Self {
        Self { name: "an unnamed light stage image".into(), lazy: false, held: Mutex::new(Held { pixels: Some(image), ..Held::default() }) }
    }

    /// An image held as its decode alone: no pixels until a bind uploads it.
    pub fn lazy(name: impl Into<String>, source: Decode) -> Self {
        Self { name: name.into(), lazy: true, held: Mutex::new(Held { source: Some(source), ..Held::default() }) }
    }

    /// An image held as its pixels and its decode, for the load to warm.
    pub fn held(name: impl Into<String>, image: Image, source: Decode) -> Self {
        Self {
            name: name.into(),
            lazy: false,
            held: Mutex::new(Held { pixels: Some(image), source: Some(source), ..Held::default() }),
        }
    }

    /// Whether the pixels are held (nothing has uploaded them, and the
    /// image was not made [`Self::lazy`]).
    pub fn holds_pixels(&self) -> bool {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).pixels.is_some()
    }

    /// Uploads the image with each of `biases` while the load screen is
    /// up, then takes the pixels: a bind of a warmed bias finds its
    /// texture and decodes nothing. A bias that does not come from the
    /// load's walk (a light's resolved inputs sign other channels) still
    /// decodes at its bind, and [`Self::view`] says so.
    pub fn warm(&self, device: &wgpu::Device, queue: &wgpu::Queue, biases: &[[bool; 4]]) {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let pixels = held.pixels.take();
        for signed in biases {
            if held.views.iter().any(|(s, _)| s == signed) {
                continue;
            }
            let image = pixels.as_ref().cloned().or_else(|| held.source.as_ref().and_then(|decode| decode()));
            let Some(image) = image else {
                logging::gap!((), "a light stage image does not decode at the load");
                continue;
            };
            let view = held.upload(device, queue, *signed, image);
            held.views.push((*signed, view));
        }
    }

    /// The texture of the image with its `signed` channels biased
    /// (`native_render::program::bias_signed`), uploaded the first time and
    /// shared after. The upload takes the pixels (or decodes them, for a
    /// bias or an image the load did not warm, saying so once), so a
    /// second bias or another device decodes again; an image with no
    /// decode logs the gap and gives `None`.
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
        let from_source = held.pixels.is_none();
        let image = held
            .pixels
            .take()
            .or_else(|| held.source.as_ref().and_then(|decode| decode()));
        let Some(image) = image else {
            return logging::gap!(None, "a light stage image was uploaded with another signed-channel bias ({signed:?}), or does not decode again, and its pixels went with it");
        };
        let view = held.upload(device, queue, signed, image);
        if from_source && held.source.is_some() && !self.lazy {
            logging::log_once!(
                warn, target: "native_lights",
                "{name}: a light stage image decoded at its first bind, not at the load; the load pass could not predict it",
                name = self.name
            );
        }
        held.views.push((signed, view.clone()));
        Some(view)
    }
}

impl Held {
    /// The texture of `image` with `signed` biased, recorded on the device.
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, signed: [bool; 4], mut biased: Image) -> wgpu::TextureView {
        native_render::program::bias_signed(&mut biased, signed);
        let view = native_render::gpu::texture(device, queue, &biased, "native light stage");
        drop(biased);
        self.device = Some(device.clone());
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted_image(decodes: &Arc<std::sync::atomic::AtomicU32>) -> Decode {
        let counted = Arc::clone(decodes);
        Arc::new(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Some(Image::from_rgba(2, 2, vec![7; 16], Vec::new()))
        })
    }

    /// Only an image held as its decode alone is lazy by design: its first
    /// bind decodes without the missed-warm warning; a held image that
    /// decodes at a bind is the one that warns.
    #[test]
    fn only_a_lazy_stage_image_binds_without_the_missed_warm_warning() {
        let decode: Decode = Arc::new(|| None);
        assert!(StageImage::lazy("a", Arc::clone(&decode)).lazy);
        assert!(!StageImage::held("b", Image::from_rgba(1, 1, vec![0; 4], Vec::new()), decode).lazy);
        assert!(!StageImage::new(Image::from_rgba(1, 1, vec![0; 4], Vec::new())).lazy);
    }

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
        let stage = StageImage::lazy("stage 0 bitmap 1 image 0", counted_image(&decodes));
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

    /// A warmed image is uploaded at the load, once per bias, and keeps no
    /// pixels: a bind of a warmed bias decodes nothing, one of another
    /// bias decodes again.
    #[test]
    fn a_warmed_stage_image_binds_without_decoding() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let decodes = Arc::new(AtomicU32::new(0));
        let stage = StageImage::held(
            "stage 0 bitmap 1 image 0",
            Image::from_rgba(2, 2, vec![7; 16], Vec::new()),
            counted_image(&decodes),
        );
        stage.warm(&ctx.device, &ctx.queue, &[[false; 4], [true, false, false, false]]);
        assert!(!stage.holds_pixels(), "the warm took the pixels");
        assert_eq!(decodes.load(Ordering::Relaxed), 0, "the warm decoded nothing");
        let first = stage.view(&ctx.device, &ctx.queue, [false; 4]).unwrap();
        let other = stage.view(&ctx.device, &ctx.queue, [true, false, false, false]).unwrap();
        assert_ne!(first.texture(), other.texture(), "one texture a bias");
        assert_eq!(decodes.load(Ordering::Relaxed), 0, "a bind of a warmed bias decodes nothing");
        stage.view(&ctx.device, &ctx.queue, [false, true, false, false]).unwrap();
        assert_eq!(decodes.load(Ordering::Relaxed), 1, "an unwarmed bias decodes at its bind");
    }
}
