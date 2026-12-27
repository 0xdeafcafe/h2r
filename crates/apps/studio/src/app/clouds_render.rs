//! Pictures of the clouds alone (docs/apps/studio/clouds-editor.md, "The
//! pictures"): the game's own cloud march (`native_render::clouds`,
//! `clouds.wgsl`) drawn offscreen over a plain sky for a camera of
//! `app::clouds_view`, lit by the map's sun at the hour.
//!
//! The march draws a quarter of the pixels a frame and blends the rest
//! from its history, so a still picture is [`SETTLE`] frames of one
//! camera, all drawn at once. The sky behind is a clear colour from the
//! sun's height ([`sky_colour`]): the map's painted sky is not drawn here,
//! so the clouds take the layer's own `ambient` for the sky's light, as
//! the game does where its sky cube is not drawn.
#[cfg(feature = "native")]
use std::path::Path;

use frame_types::RenderCamera;
use native_render::atmosphere;
use native_render::clouds::{Clock, Clouds, Sun};
use native_render::frame_graph::targets::COLOUR_FORMAT;
use sky_clouds::SkyClouds;
use sky_light::own_light::OwnLight;
#[cfg(any(test, not(feature = "native")))]
use timeline::host_clock::Instant;

#[cfg(any(test, not(feature = "native")))]
use crate::app::environment::{self as env, Preview};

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
    /// The light of the level's own sky, which the game takes in place of the
    /// layer's and the hour's.
    pub own: Option<OwnLight>,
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

/// The sun the layer's colours were picked under, or a middling one for a
/// level whose own is down.
fn picked_under(authored: [f32; 3]) -> [f32; 3] {
    if authored[2] < AUTHORED_UP { [0.6, 0.0, 0.8] } else { authored }
}

/// `layer` as it is in the page's own picture of the level now, for an eye at
/// `eye_z`: under a sky of the level's own that sky's sun or moon lights it,
/// as in the game, and else the hour over the map's.
#[cfg(any(test, not(feature = "native")))]
pub(crate) fn over_level(app: &mut crate::app::App, layer: &SkyClouds, now: Instant, eye_z: f32) -> (SkyClouds, Sun) {
    if let Some((to_light, own)) = env::picture_clouds_light(app, now) {
        return (native_render::own_light::on_clouds(layer, &own), Sun::Fixed(to_light));
    }
    match env::preview_now(app, now) {
        Some(day) => over_day(layer, &day, eye_z),
        // As the map was lit, which is what its colours were picked for.
        None => (*layer, sun_for(env::tag_sun(app).map(|(sun, _)| sun), layer)),
    }
}

/// `layer` in the light the picture shows the level in: the sun's through the
/// air to the layer's height, which goes on for a while after the ground has
/// none, and then what the ground has.
#[cfg(any(test, not(feature = "native")))]
fn over_day(layer: &SkyClouds, day: &Preview, eye_z: f32) -> (SkyClouds, Sun) {
    let (_, tables) = atmosphere::tables();
    let height = atmosphere::cloud_height_km(layer.altitude, eye_z);
    let sun = atmosphere::cloud_light(&tables.air, day.to_sun, picked_under(day.tag), height).map(|c| c.clamp(0.0, 2.0) * day.seen);
    let (colour, to_light) = if sun[0] > SUNSET { (sun, day.to_sun) } else { (day.light, day.to_light) };
    let lit = SkyClouds {
        sun_tint: std::array::from_fn(|c| layer.sun_tint[c] * colour[c]),
        ambient: std::array::from_fn(|c| layer.ambient[c] * day.ambient[c]),
        ..*layer
    };
    (lit, Sun::Fixed(to_light))
}

/// `layer` as the day lights it, near enough for a small picture: the sun's
/// colour through the air to the layer's height, red as it goes down, and the
/// moon after it. The game does it with the sky's own colours too
/// (`native_render::frame_graph`, `lit_clouds`).
pub fn by_day(layer: &SkyClouds, light: Daylight) -> (SkyClouds, Sun) {
    let Daylight { to_sun, authored, own } = light;
    let authored = picked_under(authored);
    let (_, tables) = atmosphere::tables();
    let height = atmosphere::cloud_height_km(layer.altitude, 0.0);
    let sun = atmosphere::cloud_light(&tables.air, to_sun, authored, height).map(|c| c.clamp(0.0, 2.0));
    let (colour, to_light) = if sun[0] > SUNSET {
        (sun, to_sun)
    } else {
        // Across the sky from the sun, as a full moon is.
        (MOONLIGHT, to_sun.map(|c| -c))
    };
    if let Some(own) = own {
        return (native_render::own_light::on_clouds(layer, &own), Sun::Fixed(to_light));
    }
    let up = ((to_sun[2] + 0.12) / 0.42).clamp(0.0, 1.0);
    let sky = NIGHT_SKY + (1.0 - NIGHT_SKY) * up * up * (3.0 - 2.0 * up);
    let lit = SkyClouds {
        sun_tint: std::array::from_fn(|c| layer.sun_tint[c] * colour[c]),
        ambient: layer.ambient.map(|c| c * sky),
        ..*layer
    };
    (lit, Sun::Fixed(to_light))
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
        let colour = texture("clouds picture colour", COLOUR_FORMAT, attach | wgpu::TextureUsages::COPY_SRC);
        // The march reads the depth: all sky (cleared to 1, the far W).
        let depth = texture("clouds picture depth", wgpu::TextureFormat::Depth24PlusStencil8, attach);
        let colour_view = colour.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        Self { size, colour, colour_view, depth, depth_view }
    }
}

/// The game's own cloud pass and the targets it draws into, kept between
/// pictures (the noise is made once).
pub struct CloudPreview {
    clouds: Clouds,
    pool: gfx::ring::UploadPool,
    frame: u32,
    targets: Option<Targets>,
}

impl CloudPreview {
    pub fn new(device: &wgpu::Device) -> Self {
        Self { clouds: Clouds::new(device), pool: gfx::ring::UploadPool::default(), frame: 0, targets: None }
    }

    /// A still picture of `layer` as `light` has it, with nothing left of the
    /// one drawn before.
    pub fn still(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layer: &SkyClouds, light: Daylight, camera: &RenderCamera, size: [u32; 2]) -> &wgpu::Texture {
        self.clouds.forget();
        let (lit, sun) = by_day(layer, light);
        self.settled(device, queue, &lit, sun, camera, size, sky_colour(light.to_sun[2]))
    }

    /// [`SETTLE`] frames of `layer` for `camera` at `size`, lit by `sun`, over
    /// a plain `sky`.
    #[allow(clippy::too_many_arguments)]
    fn settled(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layer: &SkyClouds,
        sun: Sun,
        camera: &RenderCamera,
        size: [u32; 2],
        sky: [f64; 4],
    ) -> &wgpu::Texture {
        let size = [size[0].clamp(8, 4096), size[1].clamp(8, 4096)];
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.targets = Some(Targets::new(device, size));
        }
        let t = self.targets.as_ref().expect("made above");
        let [r, g, b, a] = sky;
        for _ in 0..SETTLE {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("clouds picture") });
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clouds picture sky"),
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
            self.frame = self.frame.wrapping_add(1);
            let rect = [0.0, 0.0, size[0] as f32, size[1] as f32];
            let arena = self.pool.begin();
            let mut uploads = gfx::ring::EncoderUploads { device, queue, encoder: &mut enc, arena: &arena };
            let clock = Clock { seconds: 0.0, frame: self.frame };
            self.clouds.apply(&mut uploads, &t.colour_view, (size[0], size[1]), &t.depth, 0, rect, camera, layer, sun, clock);
            arena.flush(queue);
            queue.submit([enc.finish()]);
        }
        &t.colour
    }
}

/// Copies picture `src` into `dst`, the same size and format (a card's own
/// texture).
pub fn copy(device: &wgpu::Device, queue: &wgpu::Queue, src: &wgpu::Texture, dst: &wgpu::Texture) {
    let size = wgpu::Extent3d { width: src.width().min(dst.width()), height: src.height().min(dst.height()), depth_or_array_layers: 1 };
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("clouds card copy") });
    enc.copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), size);
    queue.submit([enc.finish()]);
}

/// Draws `layer` still ([`SETTLE`] frames) for `camera` and writes it as
/// a PNG at `out`: `clouds.render`.
#[cfg(feature = "native")]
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
    let texture = preview.settled(device, queue, layer, sun, camera, size, sky_colour(dir_of(sun)[2]));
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

    /// The clouds in the page's picture keep the sun after the ground has lost
    /// it, then have the ground's moon; a sky of the level's own lights them
    /// whatever light they were given.
    #[test]
    fn the_pages_clouds_are_lit_as_the_level_under_them_is() {
        let layer = SkyClouds::default();
        let up = |deg: f32| [deg.to_radians().cos(), 0.0, deg.to_radians().sin()];
        let moon = Preview { to_light: up(40.0), to_sun: up(-40.0), moon: Some(up(40.0)), light: [0.1, 0.12, 0.2], ambient: [0.2; 3], sky: [0.2; 3], seen: 1.0, tag: up(45.0) };
        let (night, by) = over_day(&layer, &moon, 0.0);
        assert_eq!((dir_of(by), night.sun_tint[2]), (up(40.0), layer.sun_tint[2] * 0.2));
        assert_eq!(night.ambient[0], layer.ambient[0] * 0.2);
        let noon = Preview { to_light: up(45.0), to_sun: up(45.0), moon: None, light: [1.0; 3], ambient: [1.0; 3], ..moon };
        let (day, by) = over_day(&layer, &noon, 0.0);
        assert!((day.sun_tint[0] - layer.sun_tint[0]).abs() < 1e-3 && dir_of(by) == up(45.0), "the map's own sun: {:?}", day.sun_tint);
        let hidden = over_day(&layer, &Preview { seen: 0.0, light: [0.0; 3], ..noon }, 0.0).0;
        assert_eq!(hidden.sun_tint, [0.0; 3], "a ring is before the sun");

        let mut app = crate::app::App::new();
        assert_eq!(over_level(&mut app, &layer, Instant::now(), 0.0), (layer, Sun::Fallback(layer.fallback_sun())), "a level with no sky sun");
    }

    /// The sun is red as it goes down, and the moon is across the sky from it.
    #[test]
    fn a_small_picture_is_lit_by_the_hour() {
        let layer = SkyClouds::default();
        let up = |deg: f32| [deg.to_radians().cos(), 0.0, deg.to_radians().sin()];
        let at = |deg: f32| by_day(&layer, Daylight { to_sun: up(deg), authored: up(45.0), own: None });
        let red = |tint: [f32; 3]| tint[0] / tint[2].max(1e-6);
        let ((noon, _), (dusk, sun), (night, moon)) = (at(45.0), at(3.0), at(-40.0));
        assert!(red(dusk.sun_tint) > 1.5 * red(noon.sun_tint), "{:?} {:?}", dusk.sun_tint, noon.sun_tint);
        assert_eq!(dir_of(sun), up(3.0));
        assert!(dir_of(moon)[2] > 0.6 && night.ambient[0] < 0.2 * noon.ambient[0]);
        // A level whose own sun is under the horizon has its day all the same.
        let (day, _) = by_day(&layer, Daylight { to_sun: up(45.0), authored: up(-10.0), own: None });
        assert!(day.sun_tint[0] > 0.5 * layer.sun_tint[0]);
        // Under a sky of the level's own it is that sky's light.
        let own = OwnLight { lamp: [0.3, 0.1, 0.0], above: [0.02; 3], below: [0.0; 3], through: 1.0 };
        let (moonlit, _) = by_day(&layer, Daylight { to_sun: up(45.0), authored: up(45.0), own: Some(own) });
        assert_eq!((moonlit.sun_tint[0], moonlit.sun_strength), (own.lamp[0], 1.0));
        assert!(moonlit.sun_tint[2] < 0.5 * moonlit.sun_tint[0], "orange: {:?}", moonlit.sun_tint);
    }
}
