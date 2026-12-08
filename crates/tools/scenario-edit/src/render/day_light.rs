//! The time of day's light over the bake's (docs/apps/studio/light-lens.md,
//! "Studio's preview"): the level's lightmaps hold the tag's sun; a
//! surface's light now over its light then is
//!
//! ```text
//! ratio = (A * ambient + S * light * max(n.l_now, 0)) / (A + S * max(n.l_tag, 0))
//! ```
//!
//! `n` the surface normal, `A` and `S` the sky's and the sun's shares of a
//! lit texel. At the tag's sun every ratio is 1. The game's renderer draws
//! the picture; this is the reckoning readers and tests share.

/// One time of day the viewport draws: each colour a ratio over the tag's
/// sun's (1: unchanged).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayLight {
    /// Toward the light that casts now (the sun, or the moon at night).
    pub to_light: [f32; 3],
    /// Its colour and strength over the tag's sun's.
    pub light: [f32; 3],
    /// Toward the tag's sun, which the lightmaps hold.
    pub tag_to_sun: [f32; 3],
    /// The open sky's light over the tag's.
    pub ambient: [f32; 3],
    /// The painted sky's colour over the tag's.
    pub sky: [f32; 3],
}

/// A lit texel's shares: the sky's and the sun's.
pub const AMBIENT_SHARE: f32 = 0.45;
pub const SUN_SHARE: f32 = 0.55;

/// The light a surface with normal `n` takes now, in the shares of a lit
/// texel: the sky's `A * ambient` and the sun's `S * light * max(n.l, 0)`.
/// The ratio is this over what the bake holds, so a ratio alone says
/// nothing of which surface is the brighter.
pub fn live(day: &DayLight, n: [f32; 3]) -> [f32; 3] {
    let now = (n[0] * day.to_light[0] + n[1] * day.to_light[1] + n[2] * day.to_light[2]).max(0.0);
    std::array::from_fn(|i| AMBIENT_SHARE * day.ambient[i] + SUN_SHARE * day.light[i] * now)
}

/// The ratio one surface takes (the shader's, for tests and readers):
/// `n` its normal.
pub fn ratio(day: &DayLight, n: [f32; 3]) -> [f32; 3] {
    let tag = (n[0] * day.tag_to_sun[0] + n[1] * day.tag_to_sun[1] + n[2] * day.tag_to_sun[2]).max(0.0);
    let then = AMBIENT_SHARE + SUN_SHARE * tag;
    let live = live(day, n);
    std::array::from_fn(|i| (live[i] / then).clamp(0.0, 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(to_light: [f32; 3], light: f32, ambient: f32) -> DayLight {
        DayLight { to_light, light: [light; 3], tag_to_sun: [0.0, 0.0, 1.0], ambient: [ambient; 3], sky: [ambient; 3] }
    }

    #[test]
    fn at_the_tags_sun_every_surface_keeps_its_light() {
        let d = day([0.0, 0.0, 1.0], 1.0, 1.0);
        for n in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -0.6, 0.8], [0.0, 0.0, -1.0]] {
            assert!(ratio(&d, n).iter().all(|c| (c - 1.0).abs() < 1e-5), "{n:?}");
        }
    }

    #[test]
    fn a_low_sun_lights_the_walls_facing_it_and_night_darkens_the_ground() {
        let low = day([1.0, 0.0, 0.1], 1.0, 1.0);
        let facing = ratio(&low, [1.0, 0.0, 0.0])[0];
        let away = ratio(&low, [-1.0, 0.0, 0.0])[0];
        assert!(facing > 1.0 && away <= 1.0 + 1e-6 && facing > away, "{facing} {away}");
        let night = day([0.0, 0.0, 1.0], 0.0, 0.15);
        assert!(ratio(&night, [0.0, 0.0, 1.0])[0] < 0.1);
    }
}
