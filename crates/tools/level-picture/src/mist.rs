//! A level's mists as volumes in Studio's picture
//! (docs/apps/studio/design/fog.md, "In the picture"): the pass the game
//! draws them with, `native_render::mist`.
//!
//! ```text
//!  LevelPicture::draw ─► mist::set ─► the frame graph draws them in its place
//!  a picture composed over that frame ─► MistLayer::lay, over what it has
//! ```
//!
//! No lamp of the level lights them here.

use std::sync::{Mutex, MutexGuard, PoisonError};

use frame_types::RenderCamera;
use gfx::ring::{EncoderUploads, UploadPool};
use level_frame::Attached;
use native_render::clouds::Clouds;
use native_render::frame_graph::targets::COLOUR_FORMAT;
use native_render::mist::{Level, Light, Mists, Volume};
use native_render::sun_live::TICKS_PER_SECOND;

/// Holds the mist in force, which is the whole process's, for one frame: a
/// picture drawn on another thread waits.
pub(crate) fn in_force() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `volumes` for a frame of tick `tick`, whose patches are where `seconds` of
/// drift bring them. The frame graph blows them by its ticks, which count a
/// picture's frames and not its time.
pub(crate) fn drifted(volumes: Vec<Volume>, seconds: f32, tick: u32) -> Level {
    let by = seconds * TICKS_PER_SECOND / tick.max(1) as f32;
    let blown = |v: Volume| Volume { blown: v.blown.map(|b| b * by), ..v };
    Level::new(volumes.into_iter().map(blown), [])
}

/// The mists over a picture that is not a frame of the renderer's: one with
/// more of the level laid over that frame. What it needs of the GPU is made
/// at its first draw and kept.
#[derive(Default)]
pub struct MistLayer {
    gpu: Option<Gpu>,
}

struct Gpu {
    mists: Mists,
    /// The volume that tears the mists into patches.
    tears: wgpu::TextureView,
    uploads: UploadPool,
}

impl Gpu {
    fn new(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) -> Self {
        let mut clouds = Clouds::new(device);
        clouds.make_noise(encoder, device);
        let tears = clouds.noise()[0].create_view(&Default::default());
        Self { mists: Mists::new(device), tears, uploads: UploadPool::default() }
    }
}

impl MistLayer {
    /// Another level or another place to look from: nothing of the last
    /// picture is held over into the next.
    pub fn cut(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.mists.forget();
        }
    }

    /// Draws `volumes`, `seconds` into their drift and in `light`, over what
    /// `on` has: once for each `encoder` that is submitted. Returns how many
    /// passes it made, none on a target of another format than the renderer's.
    pub fn lay(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera, volumes: Vec<Volume>, light: &Light, seconds: f32) -> u64 {
        if volumes.is_empty() || on.color_format != COLOUR_FORMAT {
            return 0;
        }
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new(&on.device, encoder));
        let level = Level::new(volumes, []);
        let arena = gpu.uploads.begin();
        let mut uploads = EncoderUploads { arena: &arena, device: &on.device, queue: &on.queue, encoder: &mut *encoder };
        let rect = [0.0, 0.0, on.size.0 as f32, on.size.1 as f32];
        let passes = gpu.mists.apply(&mut uploads, &on.color, on.size, on.depth.texture(), 0, rect, camera, &level, light, &gpu.tears, seconds);
        arena.flush(&on.queue);
        passes
    }
}

#[cfg(test)]
#[path = "mist_tests.rs"]
mod tests;
