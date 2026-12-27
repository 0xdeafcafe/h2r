//! What a cloud cover does to the light, in both builds.

/// The weather a cloud cover `c` (0 clear to 1 overcast) brings, as
/// factors over a clear sky's (docs/apps/studio/light-lens.md, "The
/// cover's weather"): the sun's strength, the sun's tint and the sky's
/// light, each 1 at a clear sky. More cover is a dimmer, greyer sun and a
/// cooler, dimmer sky light. `clouds::set_cover` moves the `clds` tag's light
/// fields by it and `environment::preview` the viewport's light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub sun: f32,
    pub tint: [f32; 3],
    pub ambient: [f32; 3],
}

/// The sun's tint and the sky's light at full cover, over a clear sky's.
const OVERCAST_TINT: [f32; 3] = [0.82, 0.86, 0.92];
const OVERCAST_AMBIENT: [f32; 3] = [0.72, 0.8, 0.95];
/// The share of the sun's strength full cover takes away.
const OVERCAST_SUN: f32 = 0.8;

/// [`Weather`] at cover `c`, clamped to 0 to 1.
pub fn weather(c: f32) -> Weather {
    let c = c.clamp(0.0, 1.0);
    let mix = |to: [f32; 3]| to.map(|t| 1.0 + (t - 1.0) * c);
    Weather { sun: 1.0 - OVERCAST_SUN * c, tint: mix(OVERCAST_TINT), ambient: mix(OVERCAST_AMBIENT) }
}

impl Weather {
    /// The factors that take a light under cover `from` to the same light
    /// under cover `to`: 1 where they are the same.
    pub fn change(from: f32, to: f32) -> Weather {
        let (a, b) = (weather(from), weather(to));
        let ratio = |x: [f32; 3], y: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| y[i] / x[i]) };
        Weather { sun: b.sun / a.sun, tint: ratio(a.tint, b.tint), ambient: ratio(a.ambient, b.ambient) }
    }
}
