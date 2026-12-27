//! A level's clouds with depth over a picture that is not a frame of the
//! renderer's (docs/apps/studio/design/skybox.md, "In the browser"): the pass
//! the game draws them with, `native_render::clouds`.
//!
//! ```text
//!  the sky the map wears ─► six small faces ─► the light round the clouds
//!  colour, depth ─► CloudLayer::lay ─► the clouds over the open sky, and
//!                                      their shadows on the level
//! ```
//!
//! A frame of the renderer's own takes them by `level_frame::Look::clouds`, and
//! the sky the map wears by [`crate::LevelPicture`], which gives it to them.

use std::f32::consts::PI;
use std::sync::Arc;

use frame_types::RenderCamera;
use gfx::ring::{EncoderUploads, UploadPool};
use level_frame::Attached;
use native_render::clouds::{Clock, Clouds, SKY_SIZE, Sun};
use native_render::frame_graph::targets::COLOUR_FORMAT;
use sky_clouds::SkyClouds;

use crate::dress::{Dome, Dressing};

/// The pictures of one place before the clouds are still. Each marches a quarter
/// of them and takes the rest from the ones before it, from a start with
/// none of them they are still after this many.
const SETTLE: u32 = 48;
/// Places a face's texel is read at, each way: it is as wide as many pixels
/// of the sky's picture.
const READS: u32 = 4;

/// The clouds over a picture. What it needs of the GPU is made at its first
/// draw and kept.
#[derive(Default)]
pub struct CloudLayer {
    gpu: Option<Gpu>,
    /// What the last picture had, and how many were alike.
    last: Option<(RenderCamera, SkyClouds, Sun, (u32, u32))>,
    alike: u32,
}

struct Gpu {
    clouds: Clouds,
    uploads: UploadPool,
    frame: u32,
    /// The map's dressing whose sky the clouds take their light from.
    sky: Option<Arc<Dressing>>,
}

impl CloudLayer {
    /// Whether the next picture is another though nothing was changed: the
    /// wind takes them along, or they are not still yet.
    pub fn moves(&self, layer: &SkyClouds) -> bool {
        layer.wind != [0.0; 2] || self.alike < SETTLE
    }

    /// Draws `layer`, lit by `sun` and by the sky of `under`, `seconds` into
    /// its drift, over what `on` has: once for each `encoder` that is
    /// submitted. Returns how many passes it made, none on a target of another
    /// format than the renderer's.
    #[allow(clippy::too_many_arguments)]
    pub fn lay(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera, layer: &SkyClouds, sun: Sun, under: Option<&Arc<Dressing>>, seconds: f32) -> u64 {
        if on.color_format != COLOUR_FORMAT {
            return 0;
        }
        let now = Some((*camera, *layer, sun, on.size));
        let other = self.last.is_some_and(|last| last.1 != *layer);
        self.alike = if self.last == now { self.alike.saturating_add(1) } else { 0 };
        self.last = now;
        let gpu = self.gpu.get_or_insert_with(|| Gpu {
            // They shade the level, as the game's do where its sun casts.
            clouds: Clouds::new(&on.device).casting(|| true),
            uploads: UploadPool::default(),
            frame: 0,
            sky: None,
        });
        if gpu.follow(on, encoder, under.filter(|d| d.sky.is_some())) {
            self.alike = 0;
            gpu.clouds.start_over();
        } else if other {
            gpu.clouds.start_over();
        }
        gpu.frame = gpu.frame.wrapping_add(1);
        let arena = gpu.uploads.begin();
        let mut uploads = EncoderUploads { arena: &arena, device: &on.device, queue: &on.queue, encoder: &mut *encoder };
        let rect = [0.0, 0.0, on.size.0 as f32, on.size.1 as f32];
        let clock = Clock { seconds, frame: gpu.frame };
        let passes = gpu.clouds.apply(&mut uploads, &on.color, on.size, on.depth.texture(), 0, rect, camera, layer, sun, clock);
        arena.flush(&on.queue);
        passes
    }
}

impl Gpu {
    /// Has the clouds take their light from the sky of `under`. With none they
    /// have their own (`SkyClouds::ambient`), as in the game under no sky.
    /// Answers whether it is another sky than before.
    fn follow(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, under: Option<&Arc<Dressing>>) -> bool {
        let same = match (&self.sky, under) {
            (Some(had), Some(now)) => Arc::ptr_eq(had, now),
            (None, None) => true,
            _ => false,
        };
        if same {
            return false;
        }
        self.sky = under.cloned();
        let dome = under.and_then(|d| d.sky.as_ref());
        self.clouds.sky_cube(&on.device).give(&on.device, &on.queue, encoder, &faces(dome));
        true
    }
}

/// The way in the world that the place `s`, `t` (0 to 1, from its first texel)
/// of face `face` of the clouds' cube looks: +x, -x, +y, -y, +z, -z, with the
/// world's z turned.
fn way(face: u32, s: f32, t: f32) -> [f32; 3] {
    let (s, t) = (2.0 * s - 1.0, 2.0 * t - 1.0);
    let [x, y, z] = match face {
        0 => [1.0, -t, -s],
        1 => [-1.0, -t, s],
        2 => [s, 1.0, t],
        3 => [s, -1.0, -t],
        4 => [s, -t, 1.0],
        _ => [-s, -t, -1.0],
    };
    [x, y, -z]
}

/// The colour of `dome` along `way`, as `dress.wgsl` finds it.
fn looked(dome: &Dome, way: [f32; 3]) -> [u8; 3] {
    let long = way.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-6);
    let u = (0.5 - way[1].atan2(way[0]) / (2.0 * PI)).rem_euclid(1.0);
    let v = (way[2] / long).clamp(-1.0, 1.0).acos() / PI;
    let place = |share: f32, all: u32| ((share * all as f32) as u32).min(all - 1) as usize;
    let at = (place(v, dome.height) * dome.width as usize + place(u, dome.width)) * 4;
    [dome.rgba[at], dome.rgba[at + 1], dome.rgba[at + 2]]
}

/// The faces of the clouds' cube under `dome`, black with none, which is no
/// sky (`native_render::clouds::SkyCube`).
pub(crate) fn faces(dome: Option<&Dome>) -> [Vec<u8>; 6] {
    [0, 1, 2, 3, 4, 5].map(|n| dome.map_or_else(|| vec![0; (SKY_SIZE * SKY_SIZE * 4) as usize], |dome| face(dome, n)))
}

/// Face `face` of the clouds' cube, as `dome` has the sky there.
fn face(dome: &Dome, face: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((SKY_SIZE * SKY_SIZE * 4) as usize);
    let across = (SKY_SIZE * READS) as f32;
    for (y, x) in (0..SKY_SIZE).flat_map(|y| (0..SKY_SIZE).map(move |x| (y, x))) {
        let mut sum = [0_u32; 3];
        for (j, i) in (0..READS).flat_map(|j| (0..READS).map(move |i| (j, i))) {
            let at = |texel: u32, part: u32| ((texel * READS + part) as f32 + 0.5) / across;
            for (sum, c) in sum.iter_mut().zip(looked(dome, way(face, at(x, i), at(y, j)))) {
                *sum += u32::from(c);
            }
        }
        out.extend(sum.map(|c| (c / (READS * READS)) as u8));
        out.push(255);
    }
    out
}

#[cfg(test)]
#[path = "clouds_tests.rs"]
mod tests;
