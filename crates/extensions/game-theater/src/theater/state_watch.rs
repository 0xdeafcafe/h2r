//! Watching a film from its state track (docs/live/theater-state/theater.md, "Playing the
//! state track"): `theater_state::Playback` steps the film's frames and its
//! particles at 30 Hz, and each display frame its sample becomes the
//! `FrameScene` the renderer draws, published through
//! `render_bridge::scene_step::publish_with` in place of the scene the
//! guest-read step builds. Nothing of the guest simulation runs for it and
//! nothing is verified against a digest: the film's own state is the
//! picture.
//!
//! ```text
//! display frame ─ dt ─> Playback::advance ─> sample ─> Rig::camera ─> set_view
//!                                              │                          │
//!                                              └── scene::scene ──────────┘
//!                                                      │  (objects: Models, sparks: Particles)
//!                                                      v
//!                                  scene_step::publish_with ──> renderer
//! ```
//!
//! The particles' inputs 12 and 13 read the view of the camera the previous
//! frame drew with ([`theater_state::playback::Playback::set_view`]): the
//! `RenderCamera`'s position, forward and up, not the renderer's view
//! globals.

use anyhow::Result;
use render_bridge::scene_step;
use theater_state::camera::{CameraGap, Rig};
use theater_state::particles::EffectDefs;
use theater_state::playback::{Blocks, Playback};
use theater_state::scene::{self, Gaps, Models};

/// A film being watched from its state track.
pub struct StateWatch<B: Blocks> {
    pub playback: Playback<B>,
    pub rig: Rig,
    /// What the scenes could not draw, for the log and `theater.status`.
    pub gaps: Gaps,
    /// Why the camera held its last place, if it did.
    pub camera_gap: Option<CameraGap>,
    /// Scenes the renderer took.
    pub published: u64,
}

impl<B: Blocks> StateWatch<B> {
    pub fn new(playback: Playback<B>, rig: Rig) -> Self {
        Self { playback, rig, gaps: Gaps::default(), camera_gap: None, published: 0 }
    }

    /// One display frame: `dt` seconds on, then the scene drawn. `false`
    /// when there was no frame to draw or the builder refused the scene.
    pub fn frame(&mut self, dt: f32, defs: &dyn EffectDefs, models: &dyn Models) -> Result<bool> {
        self.playback.advance(dt, defs)?;
        let Some(sample) = self.playback.sample() else {
            return Ok(false);
        };
        let (camera, gap) = self.rig.camera(&sample);
        self.camera_gap = gap;
        let sparks = self.playback.particles.draw(sample.alpha).collect::<Vec<_>>();
        let tick = self.playback.clock.tick;
        let gaps = &mut self.gaps;
        let published = scene_step::publish_with(|builder, mut id| {
            id.tick = tick;
            scene::scene(builder, id, camera, &sample, sparks, models, gaps).ok().flatten()
        });
        drop(sample);
        self.playback.set_view(&camera);
        self.published += u64::from(published);
        Ok(published)
    }

    /// Jump to `tick`: the frame and the sparks a straight run holds there.
    pub fn seek(&mut self, tick: u32, defs: &dyn EffectDefs) -> Result<()> {
        self.playback.seek(tick, defs)
    }
}
