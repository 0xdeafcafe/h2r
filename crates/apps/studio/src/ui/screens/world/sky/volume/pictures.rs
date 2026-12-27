//! The pane's small pictures: a layer from the ground, drawn by the game's
//! own march (`app::clouds_render`) at an hour of the day.

use std::collections::HashMap;

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use native_render::frame_graph::targets::COLOUR_FORMAT;
use sky_clouds::SkyClouds;

use crate::app::clouds_render::{self, CloudPreview, Daylight};
use crate::app::clouds_view;
use crate::viewport::Gpu;

/// A picture's size in pixels: a small card's shape, at twice its size and
/// more.
const SIZE: [u32; 2] = [240, 142];
/// How far round from the sun the pictures look, in degrees: near enough for
/// the light through the clouds to show, with the sun outside.
const ROUND: f32 = 50.0;

struct Picture {
    texture: wgpu::Texture,
    id: ExternalTextureId,
    /// What it is of.
    key: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Pictures {
    march: Option<CloudPreview>,
    all: HashMap<String, Picture>,
    /// One was drawn in this frame, and the others wait for the next.
    drew: bool,
}

/// What a picture is of, as bytes: another one is drawn again. The sun goes
/// by a degree or so at a time, so a day that runs does not draw them all in
/// each frame.
fn key(layer: &SkyClouds, light: Daylight) -> (Vec<u8>, Daylight) {
    let coarse = |way: [f32; 3]| way.map(|c| (c * 50.0).round() / 50.0);
    let light = Daylight { to_sun: coarse(light.to_sun), authored: coarse(light.authored), own: light.own };
    let mut key = sky_clouds::tag::write_root(layer);
    let own = light.own.map(|own| own.values());
    for c in light.to_sun.iter().chain(&light.authored).chain(own.iter().flatten()) {
        key.extend_from_slice(&c.to_le_bytes());
    }
    (key, light)
}

impl Pictures {
    pub(super) fn begin(&mut self) {
        self.drew = false;
    }

    /// The picture `name`, of `layer` in `light`. One that is out of date is
    /// drawn `at_once`, or when none was drawn before it in this frame.
    pub(super) fn show(&mut self, gpu: &mut Gpu<'_>, name: &str, layer: &SkyClouds, light: Daylight, at_once: bool) -> Option<TextureId> {
        let (key, light) = key(layer, light);
        if self.all.get(name).is_none_or(|p| p.key != key) {
            crate::perf::keep_drawing("clouds pictures");
            if at_once || !std::mem::replace(&mut self.drew, true) {
                self.draw(gpu, name, layer, light, key);
            }
        }
        self.all.get(name).map(|p| p.id.texture_id())
    }

    fn draw(&mut self, gpu: &mut Gpu<'_>, name: &str, layer: &SkyClouds, light: Daylight, key: Vec<u8>) {
        if !self.all.contains_key(name) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("clouds pane picture"),
                size: wgpu::Extent3d { width: SIZE[0], height: SIZE[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: COLOUR_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let Ok(id) = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())) else { return };
            self.all.insert(name.to_owned(), Picture { texture, id, key: Vec::new() });
        }
        let azimuth = light.authored[1].atan2(light.authored[0]).to_degrees() + ROUND;
        let camera = clouds_view::look_up(layer, azimuth, SIZE);
        let march = self.march.get_or_insert_with(|| CloudPreview::new(gpu.device));
        let drawn = march.still(gpu.device, gpu.queue, layer, light, &camera, SIZE);
        if let Some(picture) = self.all.get_mut(name) {
            clouds_render::copy(gpu.device, gpu.queue, drawn, &picture.texture);
            picture.key = key;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_drawn_again_for_another_layer_or_hour_and_not_for_a_moment() {
        let light = |deg: f32| {
            let way = [deg.to_radians().cos(), 0.0, deg.to_radians().sin()];
            Daylight { to_sun: way, authored: [0.6, 0.0, 0.8], own: None }
        };
        let layer = SkyClouds::default();
        let was = key(&layer, light(30.0)).0;
        assert_eq!(key(&layer, light(30.05)).0, was);
        assert_ne!(key(&layer, light(35.0)).0, was);
        assert_ne!(key(&SkyClouds { coverage: 0.9, ..layer }, light(30.0)).0, was);
    }
}
