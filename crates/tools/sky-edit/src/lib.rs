//! Studio's sky (docs/apps/studio/water-and-sky.md): what is over a map, and
//! the light, fog and weather it gives it.
//!
//! - [`doc`]: [`Sky`], the document: the day, the sun, a backdrop, the layers
//!   before it, fog, weather and wind. [`Op`] changes it, and gives the op
//!   that undoes it.
//! - [`gradient`]: the colours from the horizon to straight up.
//! - [`dial`]: every number and colour of it by name, for a panel.
//! - [`arrange`]: what is done to its layers in a list, one or many.
//! - [`turn`]: the sky, or a layer of it, dragged round.
//! - [`piece`]: [`Piece`], scenery that is a shape: cut from a sky of the
//!   game's by name, or a mesh of the map's own, and how it stands.
//! - [`day`]: the clock, and where the sun stands at an hour.
//! - [`now`]: [`Now`], the sky at one moment, and its colour any way one
//!   looks.
//! - [`art`]: the pictures a sky names, for its bodies and its ring.
//! - [`panorama`]: a sky as one picture: read, mended at its seam and poles,
//!   painted on, or drawn from layers.
//! - [`wash`]: one tint, temperature and brightness over a whole sky.
//! - [`light`]: the light a sky gives the map, so the two match.
//! - [`air`]: the fog of the air, rain, snow and wind.
//! - [`mist`]: mist over a level, and all of its fog as an eye sees it
//!   ([`Veils`]).
//! - [`fogs`]: air and mist to start from.
//! - [`presets`]: skies to start from.
//! - [`game`]: what of it a running game takes today, and what it cannot
//!   draw.
//!
//! Directions are unit vectors, +x north, +y west and +z up. Angles are in
//! degrees: azimuth from north towards west, and up from the horizon.
//! Colours are in linear light.
//!
//! The crate opens no file, starts no thread and knows no window.

pub mod air;
pub mod arrange;
pub mod art;
pub mod day;
pub mod dial;
pub mod doc;
pub mod fogs;
pub mod game;
pub mod gradient;
pub mod light;
pub mod looks;
pub mod mist;
pub mod now;
pub mod panorama;
pub mod piece;
pub mod presets;
pub mod turn;
pub mod wash;

pub use air::{
    Air, Area, Beyond, Fall, Falls, Fog, Frame, Lightning, Low, Ramp, Ramps, Shape, Sight, Standing, Strike, Tint,
    Volume, Weather, Wind,
};
pub use arrange::Clip;
pub use art::{Art, Pictures, Wants};
pub use day::{Clock, Day, Path};
pub use dial::{Dial, Worth};
pub use doc::{Backdrop, Clouds, Far, Halo, Kind, Layer, Lights, Lit, Op, Orb, Picture, Place, Ring, Sky, Stars, Sun};
pub use game::{Row, Shows, Today};
pub use gradient::{Gradient, Stop};
pub use light::{Lamp, Light};
pub use mist::{Plane, Sheets, Veil, Veils};
pub use now::Now;
pub use panorama::{Found, Overlay, Panorama, Patch, Stroke};
pub use piece::{Cut, GameCut, Held, Piece, Stands};
pub use wash::Wash;

/// A number that may change over the day, keyed by the hour.
pub type Number = key_curves::Keyed<f32>;
/// A colour in linear light that may.
pub type Colour = key_curves::Keyed<[f32; 3]>;

pub(crate) type Vec3 = [f32; 3];

/// Why an edit or a picture was refused. Nothing has changed when one is
/// returned.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{what}: {why}")]
pub struct Error {
    pub what: String,
    pub why: String,
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn bad(what: impl Into<String>, why: impl Into<String>) -> Error {
    Error { what: what.into(), why: why.into() }
}

/// Refuses `v` unless it is finite and in `lo..=hi`.
pub(crate) fn within(what: &str, v: f32, lo: f32, hi: f32) -> Result<()> {
    if v.is_finite() && v >= lo && v <= hi {
        Ok(())
    } else {
        Err(bad(what, format!("{v} is not between {lo} and {hi}")))
    }
}

/// 0 at 0 and below, 1 at 1 and above, and level at both.
pub(crate) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(crate) fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}

pub(crate) fn times(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] * b[i])
}

pub(crate) fn scaled(a: Vec3, k: f32) -> Vec3 {
    a.map(|v| v * k)
}

pub(crate) fn plus(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub(crate) fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `v` with a length of 1; straight up when it has none.
pub(crate) fn unit(v: Vec3) -> Vec3 {
    let long = dot(v, v).sqrt();
    if long > 1e-12 { v.map(|c| c / long) } else { [0.0, 0.0, 1.0] }
}

/// The way of an azimuth and how far up, in degrees.
pub fn way(azimuth: f32, up: f32) -> Vec3 {
    let ((sa, ca), (su, cu)) = (azimuth.to_radians().sin_cos(), up.to_radians().sin_cos());
    [cu * ca, cu * sa, su]
}

/// The azimuth, -180 to 180, and how far up a way is, in degrees.
pub fn angles(way: Vec3) -> [f32; 2] {
    let w = unit(way);
    [w[1].atan2(w[0]).to_degrees(), w[2].clamp(-1.0, 1.0).asin().to_degrees()]
}

/// Degrees from one way to another.
pub fn apart(a: Vec3, b: Vec3) -> f32 {
    let c = cross(a, b);
    dot(c, c).sqrt().atan2(dot(a, b)).to_degrees()
}

#[cfg(test)]
mod tests;
