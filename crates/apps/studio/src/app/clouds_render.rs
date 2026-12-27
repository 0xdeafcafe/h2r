//! The Clouds editor's picture (docs/apps/studio/clouds-editor.md,
//! "The picture"): the game's own cloud march (`native_render::clouds`,
//! `clouds.wgsl`) drawn offscreen over a plain sky for the editor's camera
//! (`app::clouds_view`), lit by the map's sun at the hour.
//!
//! The march draws a quarter of the pixels a frame and blends the rest
//! from its history, so a still picture is [`SETTLE`] frames of one
//! camera; the editor draws one a UI frame until it settles, and
//! `clouds.render` draws them all before it reads the picture back. The
//! sky behind is a clear colour from the sun's height ([`sky_colour`]):
//! the map's painted sky is not drawn here, so the clouds take the
//! layer's own `ambient` for the sky's light, as the game does where its
//! sky cube is not drawn.
use std::path::Path;

use frame_types::RenderCamera;
use native_render::atmosphere;
use native_render::clouds::{Clock, Clouds, Sun};
use native_render::frame_graph::targets::COLOUR_FORMAT;
use sky_clouds::SkyClouds;

/// Frames of one camera before the picture is still.
pub const SETTLE: u32 = 12;

/// The plain sky behind the clouds for a sun `sun_z` up (the to-sun
/// vector's z): day blue, dusk rose, night indigo.
pub fn sky_colour(sun_z: f32) -> [f64; 4] {
    let day = [0.36, 0.55, 0.82];
    let dusk = [0.62, 0.46, 0.42];
    let night = [0.03, 0.04, 0.09];
    let s = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        f64::from(t * t * (3.0 - 2.0 * t))
    };
    let z = sun_z.clamp(-1.0, 1.0);
    let to_dusk = s(-0.12, 0.05, z);
    let to_day = s(0.05, 0.3, z);
    let mix = |a: [f64; 3], b: [f64; 3], t: f64| -> [f64; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) };
    let c = mix(mix(night, dusk, to_dusk), day, to_day);
    [c[0], c[1], c[2], 1.0]
}

/// The direction a [`Sun`] lights from (to the sun, z up).
pub fn dir_of(sun: Sun) -> [f32; 3] {
    match sun {
        Sun::Fixed(d) | Sun::Fallback(d) => d,
    }
}

/// The sun the game's cloud pass takes (`frame_graph`, `Sun`): the map's
/// sky sun is fixed, the layer's own `sun_azimuth`/`sun_elevation` item is
/// the fallback the game uses where no sun is known.
pub fn sun_for(lights_sun: Option<[f32; 3]>, layer: &SkyClouds) -> Sun {
    lights_sun.map_or_else(|| Sun::Fallback(layer.fallback_sun()), Sun::Fixed)
}

/// Where the sun is for a small picture, and where it was when the layer's
/// colours were picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daylight {
    pub to_sun: [f32; 3],
    pub authored: [f32; 3],
}

/// A moon's light in a small picture: brighter than the game's, which the eye
/// gets used to.
const MOONLIGHT: [f32; 3] = [0.17, 0.2, 0.28];
/// So little of the sun is left at the layer that the moon lights it.
const SUNSET: f32 = 0.02;
/// An authored sun this low gives no light to go by.
const AUTHORED_UP: f32 = 0.05;
/// The light of a night sky on the clouds, over the day's.
const NIGHT_SKY: f32 = 0.12;

/// `layer` as the day lights it, near enough for a small picture: the sun's
/// colour through the air to the layer's height, red as it goes down, and the
/// moon after it. The game does it with the sky's own colours too
/// (`native_render::frame_graph`, `lit_clouds`).
pub fn by_day(layer: &SkyClouds, light: Daylight) -> (SkyClouds, Sun) {
    let Daylight { to_sun, authored } = light;
    let authored = if authored[2] < AUTHORED_UP { [0.6, 0.0, 0.8] } else { authored };
    let (_, tables) = atmosphere::tables();
    let height = atmosphere::cloud_height_km(layer.altitude, 0.0);
    let sun = atmosphere::cloud_light(&tables.air, to_sun, authored, height).map(|c| c.clamp(0.0, 2.0));
    let (colour, to_light) = if sun[0] > SUNSET {
        (sun, to_sun)
    } else {
        // Across the sky from the sun, as a full moon is.
        (MOONLIGHT, to_sun.map(|c| -c))
    };
    let up = ((to_sun[2] + 0.12) / 0.42).clamp(0.0, 1.0);
    let sky = NIGHT_SKY + (1.0 - NIGHT_SKY) * up * up * (3.0 - 2.0 * up);
    let lit = SkyClouds {
        sun_tint: std::array::from_fn(|c| layer.sun_tint[c] * colour[c]),
        ambient: layer.ambient.map(|c| c * sky),
        ..*layer
    };
    (lit, Sun::Fixed(to_light))
}

/// The march drawn over a scene's colour and depth, kept between frames
/// (the noise is made once, the history carries): the game's own cloud
/// pass, for the editor's picture ([`CloudPreview`]).
pub struct Overlay {
    clouds: Clouds,
    pool: gfx::ring::UploadPool,
    frame: u32,
}

impl Overlay {
    pub fn new(device: &wgpu::Device) -> Self {
        Self { clouds: Clouds::new(device), pool: gfx::ring::UploadPool::default(), frame: 0 }
    }

    /// Records one frame of the march over `colour` (the scene, `size`)
    /// with `depth` into `enc`.
    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        colour: &wgpu::TextureView,
        depth: &wgpu::Texture,
        size: [u32; 2],
        camera: &RenderCamera,
        layer: &SkyClouds,
        sun: Sun,
        seconds: f32,
    ) {
        self.frame = self.frame.wrapping_add(1);
        let rect = [0.0, 0.0, size[0] as f32, size[1] as f32];
        let arena = self.pool.begin();
        let mut uploads = gfx::ring::EncoderUploads { device, queue, encoder: enc, arena: &arena };
        let clock = Clock { seconds, frame: self.frame };
        self.clouds.apply(&mut uploads, colour, (size[0], size[1]), depth, 0, rect, camera, layer, sun, clock);
        arena.flush(queue);
    }

    /// Draws the layer in force (`sky_clouds::get`) over `colour` and
    /// `depth`, the scene a viewport drew, and submits it. `false` with no
    /// layer in force.
    #[allow(clippy::too_many_arguments)]
    pub fn over(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        colour: &wgpu::TextureView,
        depth: &wgpu::Texture,
        size: [u32; 2],
        camera: &RenderCamera,
        sun: Option<[f32; 3]>,
        seconds: f32,
    ) -> bool {
        let Some(layer) = sky_clouds::get() else { return false };
        let sun = sun_for(sun, &layer);
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("clouds over the viewport") });
        self.record(device, queue, &mut enc, colour, depth, size, camera, &layer, sun, seconds);
        queue.submit([enc.finish()]);
        true
    }
}

/// The picture's targets at one size.
struct Targets {
    size: [u32; 2],
    colour: wgpu::Texture,
    colour_view: wgpu::TextureView,
    depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

impl Targets {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let texture = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let attach = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let colour = texture("clouds editor colour", COLOUR_FORMAT, attach | wgpu::TextureUsages::COPY_SRC);
        // The march reads the depth: all sky (cleared to 1, the far W).
        let depth = texture("clouds editor depth", wgpu::TextureFormat::Depth24PlusStencil8, attach);
        let colour_view = colour.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        Self { size, colour, colour_view, depth, depth_view }
    }
}

/// The game's cloud march and the targets it draws into, kept between
/// frames (the noise is made once, the history carries).
pub struct CloudPreview {
    overlay: Overlay,
    targets: Option<Targets>,
    /// Bumped each time the targets are made again (a new size): the
    /// editor registers the new picture with the UI renderer.
    pub generation: u64,
}

impl CloudPreview {
    pub fn new(device: &wgpu::Device) -> Self {
        Self { overlay: Overlay::new(device), targets: None, generation: 0 }
    }

    /// The picture as last drawn.
    pub fn colour(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.colour)
    }

    /// Draws `frames` frames of `layer` for `camera` at `size`, lit by `sun` and drifted to `seconds` of wind.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layer: &SkyClouds,
        sun: Sun,
        camera: &RenderCamera,
        size: [u32; 2],
        seconds: f32,
        frames: u32,
    ) -> &wgpu::Texture {
        self.draw_over(device, queue, layer, sun, camera, size, seconds, frames, sky_colour(dir_of(sun)[2]))
    }

    /// A still picture of `layer` as `light` has it, with nothing left of the
    /// one drawn before.
    pub fn still(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layer: &SkyClouds, light: Daylight, camera: &RenderCamera, size: [u32; 2]) -> &wgpu::Texture {
        self.overlay.clouds.forget();
        let (lit, sun) = by_day(layer, light);
        self.draw_over(device, queue, &lit, sun, camera, size, 0.0, SETTLE, sky_colour(light.to_sun[2]))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_over(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layer: &SkyClouds,
        sun: Sun,
        camera: &RenderCamera,
        size: [u32; 2],
        seconds: f32,
        frames: u32,
        sky: [f64; 4],
    ) -> &wgpu::Texture {
        let size = [size[0].clamp(8, 4096), size[1].clamp(8, 4096)];
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.targets = Some(Targets::new(device, size));
            self.generation += 1;
        }
        let t = self.targets.as_ref().expect("made above");
        let [r, g, b, a] = sky;
        for _ in 0..frames.max(1) {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("clouds editor") });
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clouds editor sky"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.colour_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.overlay.record(device, queue, &mut enc, &t.colour_view, &t.depth, size, camera, layer, sun, seconds);
            queue.submit([enc.finish()]);
        }
        &t.colour
    }
}

/// Copies picture `src` into `dst`, the same size and format (a style
/// tile's own texture).
pub fn copy(device: &wgpu::Device, queue: &wgpu::Queue, src: &wgpu::Texture, dst: &wgpu::Texture) {
    let size = wgpu::Extent3d { width: src.width().min(dst.width()), height: src.height().min(dst.height()), depth_or_array_layers: 1 };
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("clouds tile copy") });
    enc.copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), size);
    queue.submit([enc.finish()]);
}

/// Draws `layer` still ([`SETTLE`] frames) for `camera` and writes it as
/// a PNG at `out`: `clouds.render`.
pub fn render_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layer: &SkyClouds,
    sun: Sun,
    camera: &RenderCamera,
    size: [u32; 2],
    out: &Path,
) -> Result<Vec<u8>, String> {
    let mut preview = CloudPreview::new(device);
    let texture = preview.draw(device, queue, layer, sun, camera, size, 0.0, SETTLE);
    let (w, h) = (texture.width(), texture.height());
    let mut rgba = crate::headless::read_texture(device, queue, texture).map_err(|e| format!("read the picture back: {e:#}"))?;
    for px in rgba.chunks_mut(4) {
        px[3] = 255;
    }
    crate::headless::write_png(out, &rgba, w, h).map_err(|e| format!("{}: {e:#}", out.display()))?;
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sky runs night, dusk, day as the sun climbs.
    #[test]
    fn the_sky_brightens_with_the_sun() {
        let lum = |c: [f64; 4]| c[0] + c[1] + c[2];
        assert!(lum(sky_colour(-0.5)) < lum(sky_colour(0.02)));
        assert!(lum(sky_colour(0.02)) < lum(sky_colour(0.6)));
        assert!(sky_colour(0.6)[2] > sky_colour(0.6)[0], "a day sky is blue");
    }

    /// The sun is red as it goes down, and the moon is across the sky from it.
    #[test]
    fn a_small_picture_is_lit_by_the_hour() {
        let layer = SkyClouds::default();
        let up = |deg: f32| [deg.to_radians().cos(), 0.0, deg.to_radians().sin()];
        let at = |deg: f32| by_day(&layer, Daylight { to_sun: up(deg), authored: up(45.0) });
        let red = |tint: [f32; 3]| tint[0] / tint[2].max(1e-6);
        let ((noon, _), (dusk, sun), (night, moon)) = (at(45.0), at(3.0), at(-40.0));
        assert!(red(dusk.sun_tint) > 1.5 * red(noon.sun_tint), "{:?} {:?}", dusk.sun_tint, noon.sun_tint);
        assert_eq!(dir_of(sun), up(3.0));
        assert!(dir_of(moon)[2] > 0.6 && night.ambient[0] < 0.2 * noon.ambient[0]);
        // A level whose own sun is under the horizon has its day all the same.
        let (day, _) = by_day(&layer, Daylight { to_sun: up(45.0), authored: up(-10.0) });
        assert!(day.sun_tint[0] > 0.5 * layer.sun_tint[0]);
    }
}
