//! The view's lighting. The Lighting row (`graphics.lighting`,
//! docs/engine/native-render/post/graphics-options.md) holds `retail`,
//! `evolved` (`Lighting::Dynamic`: Vibey lighting's per-pixel chosen lights,
//! docs/engine/native-render/lighting/vibey-lighting.md) and `dynamic`;
//! `H2_LIGHTING` also takes the relight review values, which are launch
//! values with no row.

pub use gfx::external::Lighting;

use crate::options::Shadows;
use crate::render_scale::MAX_SCALE;

/// Parses the lighting selected at startup. Empty is retail; `evolved` and
/// `vibey`, the names of a removed value, are Dynamic (as the Lighting
/// row's file value, `game::graphics_options::LIGHTING`).
pub fn lighting_from(value: Option<&str>) -> Result<Lighting, String> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(Lighting::Retail),
        Some(v) if v.eq_ignore_ascii_case("retail") => Ok(Lighting::Retail),
        Some(v) if v.eq_ignore_ascii_case("dynamic")
            || v.eq_ignore_ascii_case("evolved")
            || v.eq_ignore_ascii_case("vibey") =>
        {
            Ok(Lighting::Dynamic)
        }
        Some(v) => Lighting::relight_from_name(v)
            .ok_or_else(|| format!("H2_LIGHTING={v:?}: expected retail, dynamic, relight-on or relight-off")),
    }
}

/// [`lighting_from`] of the environment.
pub fn lighting() -> Result<Lighting, String> {
    lighting_from(std::env::var("H2_LIGHTING").ok().as_deref())
}

/// The factor shadow maps are made at for render scale `scale`: 1 for the
/// Shadows row's Retail and Off (Off draws the lights' maps as Retail and
/// no object shadow); for High and Ultra the render scale, at least 2,
/// so a one-tap edge is sharper than retail's filtered one at 1x too.
pub fn shadow_scale(scale: u32, shadows: Shadows) -> u32 {
    match shadows {
        Shadows::Retail | Shadows::Off => 1,
        Shadows::High | Shadows::Ultra => scale.clamp(2, MAX_SCALE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_parse_and_sharp_shadows_are_at_least_twice() {
        assert_eq!(lighting_from(None), Ok(Lighting::Retail));
        assert_eq!(lighting_from(Some(" Evolved ")), Ok(Lighting::Dynamic), "a removed name reads as Dynamic");
        assert_eq!(lighting_from(Some("vibey")), Ok(Lighting::Dynamic), "a removed name reads as Dynamic");
        assert!(lighting_from(Some("e3")).is_err());
        assert_eq!(lighting_from(Some("Dynamic")), Ok(Lighting::Dynamic));
        assert_eq!(lighting_from(Some("relight-off")), Ok(Lighting::RelightOff));
        assert!(lighting_from(Some("bright")).is_err());
        assert_eq!(shadow_scale(1, Shadows::High), 2);
        assert_eq!(shadow_scale(4, Shadows::Ultra), 4);
        assert_eq!(shadow_scale(4, Shadows::Retail), 1);
        assert_eq!(shadow_scale(4, Shadows::Off), 1);
    }
}
