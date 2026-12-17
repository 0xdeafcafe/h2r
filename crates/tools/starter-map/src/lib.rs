//! File > New map (docs/apps/studio/editor.md, "New maps"): a derived map
//! package (`[base] derived = true`) that boots and plays at once, built
//! from a template of ours ([`SOURCE`], `content/new-map/courtyard.yaml`)
//! over a disc map's tags.
//!
//! [`build::build`] in order:
//!
//! 1. **The floor.** The template's `ground` is a one-bay stage layout:
//!    the content stage's fresh build (`content_kit::stage::map::build_over`) makes
//!    the structure BSP (floor render mesh, collision from the collision
//!    compiler with its MOPP, one cluster), the lightmap from the bay's
//!    sun and sky fill, and the sky, over the base's globals and shaders.
//!    A template with a `structure` (`blockout_build::Document`, docs/apps/studio/blockout.md)
//!    has its brushes as that structure BSP in place of the bay's floor
//!    (`content_kit::stage::brushed`); the bay still gives the lights and
//!    the sky, and the document is saved as `sources/<map>/blockout.yaml`.
//!    A campaign map first empties the base's AI, script and object-name
//!    blocks the template lists, and gets one squad, one zone of firing
//!    positions and an order ([`ai`]).
//! 2. **The pieces.** The walls, the ramp and the cover are block-out
//!    pieces: each definition installed by the block-out build
//!    (`forge_build::blockout::install`: `bloc`, render model, `coll` from
//!    the collision compiler, a fixed `phmo`) with a crate palette row,
//!    so the map is edited later with the same pieces.
//! 3. **The placements.** A scenario-edit recipe places the crates, the
//!    spawns, the netgame flags and the equipment through a `Session`, so
//!    each is checked as the editor checks it. The scenario read back
//!    must cover every mode the template claims ([`coverage`]).
//! 4. **The package.** [`build::write`] saves it as the editor saves a new
//!    map: the built map as the first layer, the placements as the second.
//!
//! The base's tags come through `tags::repo::TagSource`: a disc map today
//! ([`build::build`] over `MapSource`), the extracted tag tree with
//! [`build::build_over`] and `content_kit::stage::map::Base::from_repo`. A
//! tag-workspace project plugs in at the same place: it is a `TagSource`
//! and a `Base`, and adds its own tags to the closure through
//! `content_kit::stage::map::Over::roots`.
#![forbid(unsafe_code)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod ai;
pub mod build;
pub mod coverage;
pub mod incursion;
pub mod navigation;
#[cfg(test)]
mod navigation_tests;
pub mod template;

pub use build::{
    BLOCKOUT_FILE, Built, Mesh, RESTRUCTURED, Request, Written, build, build_over_with, build_with,
    load_mesh, open, package_map, restructure, shader_of, write,
};
pub use coverage::Census;
pub use template::{FlagKind, Kind, Mode, Template, Volume};

/// The starter map's build version: part of every build key.
pub const VERSION: u32 = 10;

/// Shared by the game and Director when negotiating live region support.
pub const INCURSION_PROTOCOL: &str = "incursion-native-v7";

/// The template shipped with the repository: the courtyard, walls, a ramp
/// and a platform as structure and cover as crates.
pub const SOURCE: &str = include_str!("../../../../content/new-map/courtyard.yaml");

/// The empty template: a floor plate under the sky, and the spawns and
/// flags of every mode.
pub const EMPTY: &str = include_str!("../../../../content/new-map/empty.yaml");

/// The weapon range: a lane with a bench of weapons two units ahead of the
/// spawn and targets at 10, 25 and 45 units (`h2 vr --range`).
pub const RANGE: &str = include_str!("../../../../content/new-map/range.yaml");

/// Incursion's scenario: a start pad under the sky and a play volume of
/// 42 x 14 lattice cells of 32 units for live terrain patches, with the
/// vehicles, the ground shaders and the sky the mode draws on kept from
/// the base (docs/apps/studio/notes/2026-12-14-incursion-scenario.md).
pub const INCURSION: &str = include_str!("../../../../content/new-map/incursion.yaml");

/// The templates `map.new {template}` names, by name.
pub const TEMPLATES: [(&str, &str); 4] =
    [("courtyard", SOURCE), ("empty", EMPTY), ("range", RANGE), ("incursion", INCURSION)];

/// What can go wrong making a new map.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The template is not one this build makes.
    #[error("new map template: {0}")]
    Template(String),
    /// The name asked for is not a map name.
    #[error("new map name: {0}")]
    Name(String),
    /// The floor, lightmap, sky or fresh build failed.
    #[error(transparent)]
    Stage(#[from] content_kit::stage::Error),
    /// The base map lacks what the template names, or the disc lacks the
    /// base.
    #[error("new map base: {0}")]
    Base(String),
    /// The block-out pieces did not install.
    #[error("new map pieces: {0}")]
    Pieces(String),
    /// The brushes of the structure did not build.
    #[error("new map structure: {0}")]
    Structure(String),
    /// A placement was refused.
    #[error("new map placements: {0}")]
    Place(String),
    /// The built scenario does not cover a mode the template claims.
    #[error("new map modes: {0}")]
    Coverage(String),
    /// Writing the package failed.
    #[error("new map package: {0}")]
    Package(String),
}

/// Result for new maps.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod incursion_tests;
#[cfg(test)]
mod range_tests;
#[cfg(test)]
mod structure_tests;
#[cfg(test)]
mod tests;
