//! A level's weather in Halo 2's own terms (docs/apps/studio/weather.md):
//! what a sky document's rain, snow or ash is as the game's own `weat` tag,
//! and where under a level's roofs none of it falls.
//!
//! - [`fall`]: which of the disc's weather tags a document becomes, and the
//!   tag's numbers scaled by the document's.
//! - [`dry`]: the places kept dry, as the game's weather polyhedra.
//! - [`outside`]: the clusters it falls in.
//! - [`carried`]: the document itself, in a tag of our own beside them.
//!
//! The crate opens no file and holds nothing of the disc but the names and
//! places of its tags. +z is up; a unit is ten feet.

pub mod carried;
pub mod dry;
pub mod fall;
mod outline;
pub mod outside;

pub use carried::{Carried, Legacy, goes};
pub use dry::{Dry, MOST, Place};
pub use fall::{Falling, Kind, Tag};
use sky_edit::Sky;

/// What of `sky` falls at the hour a map is built at, and what of it does not.
pub fn now(sky: &Sky) -> (Option<Falling>, Option<String>) {
    let hour = sky.day.hour(0.0);
    // The haze over the horizon is what is lit in the air. A sky behind a
    // picture that is not here is taken as it is without.
    let light = sky.at(hour, 0.0, None).map(|now| now.light().horizon);
    let light = light.map_or([0.7; 3], |l| l.map(|v| v.max(0.0).powf(1.0 / 2.2).min(1.0)));
    fall::falling(sky, hour, light)
}
