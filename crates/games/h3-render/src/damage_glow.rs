//! Halo 3's default damage glow (docs/engine/native-render/ui/native-hud-overlay.md,
//! "The damage glow"): what a hit draws on Halo 3's HUD when its damage
//! effect carries no directional flash of its own, as a weapon of another
//! game's does. The Halo 3 HUD's marker (`hud_kit_core::damage_glow::SPECIAL`,
//! written by `h3_convert::hud`) is claimed here, so Halo 3 supplies the
//! default for every other game's weapons; an effect with its own flash
//! (a converted Halo 3 damage effect) keeps it.

use hud_kit_core::damage_glow::{DefaultGlow, Flash, SPECIAL};

/// `globals\damage_responses\impact_bullet_slow`'s directional flash, the
/// bullet response of the assault rifle, magnum and spiker (V midship and
/// lockout `drdf`; docs/games/h3/notes/2026-12-15-damage-feedback-evidence.md):
/// 0.5 s, early, size 0.35, inner 0.4, outer 0.05.
pub const SHIELDED: Flash = Flash { duration: 0.5, fade: 3, size: 0.35, inner: 0.4, outer: 0.05, colour: [0.5, 0.0, 0.5, 0.75] };
pub const UNSHIELDED: Flash = Flash { colour: [0.5, 0.9, 0.0, 0.0], ..SHIELDED };

/// The default's name in the agent read.
pub const NAME: &str = "halo3 impact_bullet_slow";

/// Halo 3's default glow.
pub struct Halo3Glow;

impl DefaultGlow for Halo3Glow {
    fn name(&self) -> &'static str {
        NAME
    }
    fn claims(&self, special: u16) -> bool {
        special == SPECIAL
    }
    fn flash(&self, shielded: bool) -> Flash {
        if shielded { SHIELDED } else { UNSHIELDED }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halo_3s_hud_marker_takes_the_slow_bullets_flash_by_class() {
        assert!(Halo3Glow.claims(SPECIAL));
        assert_eq!(Halo3Glow.flash(true).colour, [0.5, 0.0, 0.5, 0.75]);
        assert_eq!(Halo3Glow.flash(false).colour, [0.5, 0.9, 0.0, 0.0]);
        assert_eq!(Halo3Glow.flash(false).duration, 0.5);
    }
}
