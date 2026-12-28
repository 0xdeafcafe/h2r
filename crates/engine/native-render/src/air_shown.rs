//! How light in the air is shown: the mist's and what falls'
//! (docs/engine/native-render/post/weather.md, "How bright it is").
//!
//! A sky of the level's own, and the ground under it, are drawn by a gamma
//! curve: light 1 is white and 0.2 is half way there. The mist and what falls
//! are stored by an exposure, which makes 0.2 a sixth. By day what hangs in
//! such a sky takes the sky's curve ([`by_day`]); the clouds do the same with
//! the sky's light on them (`clouds::light::seen_as_sky`).
//!
//! The shaders have this in `air_shown.wgsl`; the functions here are its twins.

/// What the shaders put ahead of themselves.
pub(crate) const WGSL: &str = include_str!("air_shown.wgsl");

#[cfg(test)]
const EXPOSURE: f32 = 0.9;
#[cfg(test)]
const GAMMA: f32 = 2.2;
#[cfg(test)]
const KNEE: f32 = 0.8;

/// `air_shown`.
#[cfg(test)]
fn shown(light: f32) -> f32 {
    1.0 - (-EXPOSURE * light).exp()
}

/// `air_as_sky`.
#[cfg(test)]
fn as_sky(light: f32) -> f32 {
    let whole = light.max(1e-7).powf(1.0 / GAMMA);
    let over = (whole - KNEE).max(0.0) / (1.0 - KNEE);
    whole.min(KNEE) + (1.0 - KNEE) * (1.0 - (-over).exp())
}

/// `air_by_day`.
#[cfg(test)]
fn by_day(light: f32, day: f32) -> f32 {
    if day <= 0.0 {
        return light;
    }
    let open = -(1.0 - as_sky(light)).max(1e-3).ln() / EXPOSURE;
    light + (open - light) * day
}

#[cfg(test)]
mod tests;
