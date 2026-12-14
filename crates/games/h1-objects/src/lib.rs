//! Halo 1 sandbox objects as Halo 2 tags.
//!
//! - [`h1`] reads Halo 1 Xbox `weap`, `proj`, `eqip`, `bipd`, `vehi`,
//!   `coll` and `phys` tags out of a cache file, through [`h1_map::H1Map`].
//!   [`refs`] finds any tag's references without knowing its layout (used
//!   for `effe`, `jpt!`, `snd!`, `cont` and `ligh`, whose bodies are not
//!   read).
//! - [`sandbox::Objects`]: the objects a converted multiplayer map's
//!   spawns name, for `h1_convert`'s Halo 1 sandbox.
//! - [`coll::convert_collision`] builds a Halo 2 `coll` from a Halo 1 one,
//!   with BSP physics slots (Havok's view) for scenery.
//! - [`facets`] reads a converted vehicle's own drive points from its
//!   `h1mv` entry for the level build's `vehicle.drive` fill.
//! - [`query`] answers points and rays on either game's collision BSP.
//! - [`physics`] cuts a collision BSP into its solid convex cells, which
//!   [`rebuild::physics_model`] writes as a Halo 2 physics model for
//!   vehicles and devices.
//! - [`convert`] resolves Halo 1 object dependencies and builds the model,
//!   animation, collision and physics tags used by each object.
//! - [`rebuild`] writes the objects from typed definitions ([`tags::defs`]).
//!
//! - [`to_store`] puts the converted objects into the Halo 1 tag store as loose
//!   tags under `halo1\` (`docs/games/h1/asset-store.md`, slice 4).
//!
//! [`convert::Tree`] installs the resulting [`h1_assets::models::Converted`] tags
//! together into the destination [`map::build::TagSet`].
//!
//! Layouts, evidence and the tuning table: `docs/games/h1/objects/objects.md`. No
//! game data is in this crate or its tests; real maps are read only by the
//! `#[ignore]` tests.
#![forbid(unsafe_code)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod arsenal;
pub mod base;
mod biped_hits;
pub mod coll;
pub mod facets;
pub mod functions;
pub mod globals_sheet;
pub mod convert;
pub mod fingerprint;
pub mod h1;
pub mod h1hud;
pub mod health_hud;
mod particle_movement;
pub mod particles;
pub mod physics;
mod player_damage;
pub mod provenance;
pub mod parity;
pub mod query;
pub mod ragdoll;
pub mod rebuild;
pub mod refs;
pub mod sandbox;
pub mod scripted_props;
pub mod to_store;
pub mod verify;

pub use convert::Options;
pub use h1_assets::models::Converted;

/// Conversion failures.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("halo 1 map: {0}")]
    H1(#[from] h1_map::Error),
    #[error("halo 2 map: {0}")]
    H2(#[from] map::Error),
    #[error("halo 2 tags: {0}")]
    Tags(#[from] tags::Error),
    #[error("model or animation: {0}")]
    Model(#[from] h1_assets::models::Error),
    #[error("halo 1 convert: {0}")]
    Bsp(#[from] h1_convert::Error),
    #[error("truncated {0}")]
    Truncated(&'static str),
    #[error("tag is a {0}, want {group}", group = String::from_utf8_lossy(.1))]
    WrongGroup(String, [u8; 4]),
    #[error("no template: {0}")]
    NoTemplate(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("tag store: {0}")]
    Store(#[from] h1_store::Error),
    /// A Halo 1 tag the store conversion could not convert, named by map,
    /// tag and reason (recorded in the store's `errors.txt`).
    #[error("map {map}: {tag}: {why}")]
    Convert { map: String, tag: String, why: String },
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
