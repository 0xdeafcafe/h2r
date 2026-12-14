//! A Halo 3 level through the engine's day and night
//! (docs/engine/native-render/lighting/day-night.md, "Other games";
//! docs/games/h3/dynamic-lighting.md, "Day and night").
//!
//! The level's sun is its sky's ([`crate::lights::sky_sun`]), which the
//! family names to the world pass (`ShaderFamily::to_sun`); the engine's
//! live sun (`native_render::sun_live`) moves it by `sun.time` and the
//! map's world, and hands the cascades the sun or the moon. What a Halo 3
//! surface keeps from the bake follows through three words in the light
//! list's header ([`Day::words`]):
//!
//! | Baked term | Under the live light |
//! |---|---|
//! | the sun's share of the dominant light | removed and replaced with the sky sun at the current angle, visibility, strength and colour |
//! | the rest of the texel (sky and bounce) | times the sky's mean tint (`atmosphere::sky_mean_tint`), so it dims to the night floor |
//! | the atmosphere's inscatter (`h3_scatter`) | its sun direction (`c233`) turned with the true sun; its colour times the tint, a sky part's not (the sky's own tint pass dims it) |
//!
//! At the tag's sun under Lighting Dynamic nothing turns and the tint is
//! 1. The direct light still uses both live shadow maps. Under any
//! other value the words are off.

/// Where the day stands for one draw: the tag's sun, the true sun and the
/// tint, under Lighting Dynamic with a live light noted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    /// Towards the sun the level was lit for (the sky's).
    pub from: [f32; 3],
    /// Towards the true sun now (the atmosphere's).
    pub to_sun: [f32; 3],
    /// The baked sky light's and the inscatter's multiplier.
    pub tint: [f32; 3],
}

impl Day {
    /// The day of the frame being drawn: `None` unless the cascades are
    /// live (Lighting Dynamic's world stage ran) and the engine noted a
    /// light and the tag's sun. `sky`: for a sky's parts, whose colour the
    /// sky's tint pass dims, so their tint is 1.
    pub fn now(sky: bool) -> Option<Self> {
        if !native_render::sun_world::cascades_live() {
            return None;
        }
        let light = native_render::sun_live::noted_light()?;
        let from = native_render::sun_live::noted_tag()?;
        let tint = if sky { [1.0; 3] } else { native_render::atmosphere::sky_mean_tint() };
        Some(Self { from, to_sun: light.to_sun, tint })
    }

    /// The header's three words after the count (`lights.wgsl`'s
    /// `day_from`, `day_to`, `day_tint`): `day_from.w` 1 when the day is
    /// live, all zero when it is not.
    pub fn words(day: Option<Self>) -> [[f32; 4]; 3] {
        match day {
            None => [[0.0; 4]; 3],
            Some(d) => [
                [d.from[0], d.from[1], d.from[2], 1.0],
                [d.to_sun[0], d.to_sun[1], d.to_sun[2], 0.0],
                [d.tint[0], d.tint[1], d.tint[2], 0.0],
            ],
        }
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `d` turned by the rotation that takes unit `a` to unit `b` (Rodrigues:
/// `d + v x d + v x (v x d) / (1 + a . b)`, `v = a x b`); where they are
/// opposite, `d` mirrored through the plane normal to `a` (`h3_turn`).
/// `a == b` gives `d` itself, bit for bit.
pub fn turn(d: [f32; 3], a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let c = dot(a, b);
    if c < -0.9999 {
        let k = 2.0 * dot(d, a);
        return std::array::from_fn(|i| d[i] - k * a[i]);
    }
    let v = cross(a, b);
    let vd = cross(v, d);
    let vvd = cross(v, vd);
    std::array::from_fn(|i| d[i] + vd[i] + vvd[i] / (1.0 + c))
}

/// CPU reference for the page path of `h3_sun_irradiance`. The source is the
/// sky light's intensity times its solid angle, even in original shade.
#[allow(clippy::too_many_arguments)]
pub fn lit(
    e_retail: [f32; 3], texel: &[[f32; 4]; 4], n: [f32; 3], from: [f32; 3], to_light: [f32; 3],
    direct: [f32; 3], lit: f32, strength: f32, colour: [f32; 3], ambient: [f32; 3],
) -> [f32; 3] {
    let stored = crate::lights::bounded_stored_sun(texel, n, from, false, direct);
    let light = dot(n, to_light).max(0.0) * lit * strength;
    std::array::from_fn(|c| (e_retail[c] - stored[c]) * ambient[c] + direct[c] * light * colour[c])
}

#[cfg(test)]
#[path = "day_tests.rs"]
mod tests;
