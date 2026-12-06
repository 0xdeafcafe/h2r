//! Live pass switches (docs/extensions/agent/agent-api-edit.md, "Pass
//! toggles"): one per pass an object or the fog goes through, each a bit the frame
//! graph ([`crate::frame_graph`]) and the object setup read without a lock.
//! A stage names its pass with [`crate::stage::Stage::pass`]; the frame
//! graph skips a stage whose pass is off. The speaking-unit overlay is a
//! pose, not a stage: its setup (`render_bridge`'s `setup/overlay.rs`)
//! reads [`drawn`] and draws the sim's pose when it is off.
//!
//! The agent API's `render.toggle` sets them: the game declares one
//! `pass.<name>` toggle per [`Pass`] on the hot-render hub, whose setter
//! calls [`set_drawn`]. Every pass is on at start; nothing here is saved.

use std::sync::atomic::{AtomicU32, Ordering};

/// A pass an object's draw goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pass {
    /// Opaque objects: layer 3's object run and the object items of the
    /// other opaque layers (1, 5, 7, 8, 20).
    Objects,
    /// Object draws in the sorted transparents (holograms, camouflage,
    /// the transparent sections).
    TransparentObjects,
    /// The speaking-unit overlay pose (`0x000bd7ca`): a unit in dialogue
    /// draws a copy of its pose with the facial and channel clips blended
    /// over it. Off: the sim's pose is drawn.
    SpeakingOverlay,
    /// The first-person models.
    FirstPerson,
    /// Decorators.
    Decorators,
    /// The sky's model and its reflection.
    Sky,
    /// Water and the ocean.
    Water,
    /// Object shadows: the frame graph's shadow stage, the shadow filter
    /// and the private casters.
    Shadows,
    /// The post passes: the screen effects and the glow.
    Post,
    /// Every particle system: the particle stage.
    Particles,
    /// Only the distortion systems ([`Blend::Distortion`]) of the particle
    /// stage; the others draw.
    ParticleDistortion,
    /// The fog: the planar fog's screen quad and the other setup's strip
    /// (`0x00025d50`), the layer-16 fog passes and the second fog's fans
    /// (`0x00025dc0`).
    Fog,
    /// The weather plates (`0x00037a60`): the view-sized sheets the ribbon
    /// stage draws over the scene where it lies beyond the sheet's depth
    /// (`frame_graph::ribbons`, [`crate::weather_scene`]). The stage's
    /// contrails, effect quads and billboards still draw.
    Weather,
}

impl Pass {
    pub const ALL: [Pass; 13] = [
        Pass::Objects,
        Pass::TransparentObjects,
        Pass::SpeakingOverlay,
        Pass::FirstPerson,
        Pass::Decorators,
        Pass::Sky,
        Pass::Water,
        Pass::Shadows,
        Pass::Post,
        Pass::Particles,
        Pass::ParticleDistortion,
        Pass::Fog,
        Pass::Weather,
    ];

    /// The `render.toggle` name: `pass.` and the pass's short name.
    pub const fn toggle(self) -> &'static str {
        match self {
            Pass::Objects => "pass.objects",
            Pass::TransparentObjects => "pass.transparent_objects",
            Pass::SpeakingOverlay => "pass.speaking_overlay",
            Pass::FirstPerson => "pass.first_person",
            Pass::Decorators => "pass.decorators",
            Pass::Sky => "pass.sky",
            Pass::Water => "pass.water",
            Pass::Shadows => "pass.shadows",
            Pass::Post => "pass.post",
            Pass::Particles => "pass.particles",
            Pass::ParticleDistortion => "pass.particles.distortion",
            Pass::Fog => "pass.fog",
            Pass::Weather => "pass.weather",
        }
    }

    /// The pass named by its toggle.
    pub fn from_toggle(name: &str) -> Option<Pass> {
        Pass::ALL.into_iter().find(|p| p.toggle() == name)
    }

    /// What the toggle switches, for `render.toggle`'s list.
    pub const fn about(self) -> &'static str {
        match self {
            Pass::Objects => "opaque objects: layer 3's objects and the object items of layers 1, 5, 7, 8, 20 (off: skipped)",
            Pass::TransparentObjects => "objects in the sorted transparents (off: skipped)",
            Pass::SpeakingOverlay => "the speaking-unit overlay pose (off: the sim's pose is drawn)",
            Pass::FirstPerson => "the first-person models (off: skipped)",
            Pass::Decorators => "decorators (off: skipped)",
            Pass::Sky => "the sky's model and its reflection (off: skipped)",
            Pass::Water => "water and the ocean (off: skipped)",
            Pass::Shadows => "object shadows, their filter and the private casters (off: skipped)",
            Pass::Post => "the post passes: screen effects and glow (off: skipped)",
            Pass::Particles => "all particle systems (off: the particle stage is skipped)",
            Pass::ParticleDistortion => "the distortion particle systems only, heat haze and the like (off: those are skipped)",
            Pass::Fog => "the fog: the screen quad or strip, the layer-16 fog passes and the patchy fog's fans (off: skipped)",
            Pass::Weather => "the weather plates: the rain or snow sheets over what lies beyond their depth (off: skipped; the other effect items draw)",
        }
    }

    const fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// The passes switched off, a bit each.
static OFF: AtomicU32 = AtomicU32::new(0);

/// Whether `pass` draws.
pub fn drawn(pass: Pass) -> bool {
    OFF.load(Ordering::Relaxed) & pass.bit() == 0
}

/// Switches `pass` on or off from the next stage that reads it.
pub fn set_drawn(pass: Pass, on: bool) {
    if on {
        OFF.fetch_and(!pass.bit(), Ordering::Relaxed);
    } else {
        OFF.fetch_or(pass.bit(), Ordering::Relaxed);
    }
}

/// Whether a stage of `pass` (`None`: a stage of no pass) draws.
pub fn stage_drawn(pass: Option<Pass>) -> bool {
    pass.is_none_or(drawn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pass_has_its_own_toggle_and_bit() {
        let names: std::collections::HashSet<_> = Pass::ALL.iter().map(|p| p.toggle()).collect();
        assert_eq!(names.len(), Pass::ALL.len());
        let bits = Pass::ALL.iter().fold(0u32, |acc, p| {
            assert_eq!(acc & p.bit(), 0, "{p:?}");
            acc | p.bit()
        });
        assert_eq!(bits.count_ones() as usize, Pass::ALL.len());
        for p in Pass::ALL {
            assert_eq!(Pass::from_toggle(p.toggle()), Some(p));
            assert!(p.toggle().starts_with("pass."));
        }
        assert_eq!(Pass::from_toggle("pass.nope"), None);
    }

    #[test]
    fn a_pass_switched_off_is_skipped_until_switched_on() {
        // One test owns the process-wide bits: the others only read names.
        assert!(stage_drawn(None));
        for p in Pass::ALL {
            assert!(drawn(p), "{p:?} starts on");
        }
        set_drawn(Pass::Shadows, false);
        assert!(!drawn(Pass::Shadows));
        assert!(!stage_drawn(Some(Pass::Shadows)));
        assert!(stage_drawn(Some(Pass::Objects)), "one pass off leaves the others");
        assert!(stage_drawn(None), "a stage of no pass always draws");
        set_drawn(Pass::Shadows, false);
        assert!(!drawn(Pass::Shadows), "switching off twice keeps it off");
        set_drawn(Pass::Shadows, true);
        assert!(drawn(Pass::Shadows));
    }
}
