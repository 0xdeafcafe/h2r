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

use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use frame_types::RenderCamera;
use gfx::ring::{EncoderUploads, UploadPool};
use level_frame::Attached;
use native_render::clouds::Clouds;
use native_render::frame_graph::targets::COLOUR_FORMAT;
use native_render::mist::{Level, Light, Mists, Volume};
use native_render::own_light::OwnLight;
use native_render::sun_live::TICKS_PER_SECOND;

/// The mist and the own light in force are the whole process's.
static ONE: RwLock<()> = RwLock::new(());

/// The mist, the light and the weather of one frame, in force until it is
/// dropped. Frames that have none are drawn side by side; one that has some waits for the
/// others, and they for it.
pub(crate) enum InForce {
    Bare { _held: RwLockReadGuard<'static, ()> },
    Set { _held: RwLockWriteGuard<'static, ()> },
}

impl InForce {
    pub(crate) fn new(mist: Option<Level>, light: Option<OwnLight>, falling: Option<native_render::falling::Level>) -> Self {
        if mist.is_none() && light.is_none() && falling.is_none() {
            return Self::Bare { _held: ONE.read().unwrap_or_else(PoisonError::into_inner) };
        }
        let _held = ONE.write().unwrap_or_else(PoisonError::into_inner);
        native_render::mist::set(mist);
        native_render::own_light::set(light);
        native_render::falling::set(falling);
        Self::Set { _held }
    }
}

impl Drop for InForce {
    fn drop(&mut self) {
        // Also after a panic of the frame: the next one starts with none.
        if matches!(self, Self::Set { .. }) {
            native_render::mist::set(None);
            native_render::own_light::set(None);
            native_render::falling::set(None);
        }
    }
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
    /// Whose shape volume tears the mists into patches. It draws no clouds
    /// here, so none shade them.
    clouds: Clouds,
    uploads: UploadPool,
}

impl Gpu {
    fn new(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) -> Self {
        let mut clouds = Clouds::new(device);
        clouds.make_noise(encoder, device);
        Self { mists: Mists::new(device), clouds, uploads: UploadPool::default() }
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
        let passes = gpu.mists.apply(&mut uploads, &on.color, on.size, on.depth.texture(), 0, rect, camera, &level, light, &gpu.clouds, seconds);
        arena.flush(&on.queue);
        passes
    }
}

#[cfg(test)]
#[path = "mist_tests.rs"]
mod tests;
