//! Halo 3 (Xbox 360) tags converted to Halo 2 tags for the tag store
//! (docs/games/h3/import.md, docs/games/h3/geometry.md).
//!
//! A change here runs `cargo xtask import-check --game halo3` before any
//! ick build (docs/tools/import-check/import-check.md).
//!
//! - [`geometry`]: a `render_geometry` resource's vertex and index buffers,
//!   and its meshes decoded to positions, frames, texture and lightmap
//!   coordinates and triangles.
//! - [`collision`]: a Halo 3 collision BSP read from a resource, in Halo 2's
//!   layout.
//! - [`lighting`]: a BSP's static lighting as a Halo 3 lightmap bundle
//!   (docs/games/h3/lighting.md).
//! - [`rebuild`]: Halo 3's side of the launch rebuild's import seam: which
//!   converted levels' import bundles are current, and the command that
//!   imports them again (docs/games/h3/lighting.md, "The bundle").
//! - [`materials`]: Halo 3 collision materials as Halo 2 global materials.
//! - [`acoustics`]: a structure BSP's acoustics palette as Halo 2's
//!   background sound and sound environment palettes, cluster by cluster
//!   (docs/games/h3/sound.md).
//! - [`shader`]: level materials a native family draws, as the store's
//!   own Halo 3 shaders (docs/games/h3/materials.md).
//! - [`textures`]: the maps of a BSP's native materials as its texture
//!   pack, read beside the map (docs/games/h3/materials.md).
//! - [`structure`]: a level's structure BSP (`sbsp`, with its lighting
//!   tag's geometry) as a Halo 2 `sbsp` and `ltmp` for the store.
//! - [`readback`]: a written `sbsp`'s sections read back through the
//!   game's section reader, and collision surfaces as triangles, for the
//!   render geometry checks.
//! - [`visibility`]: the structure's portals as Halo 2's.
//! - [`model`]: a render model (`mode`) as a Halo 2 `mode`, skinned
//!   meshes included.
//! - [`animation`]: an animation graph (`jmad`), every animation decoded,
//!   as a Halo 2 `jmad` (docs/games/h3/animation.md).
//! - [`characters`]: the Spartan: its biped over Halo 2's player, model
//!   chain (`hlmt`, `coll`, a ragdoll `phmo`), first-person hands and body,
//!   and graphs (its own, the first-person weapons').
//! - [`player_globals`]: the `matg`'s player information, player control,
//!   falling damage and damage table as a Halo 2 `matg` sheet
//!   (docs/games/h3/bipeds.md).
//! - [`objects`]: placed scenery and devices, with their `hlmt`, `mode` and
//!   `coll`, and the level's sky, as Halo 2 tags (docs/games/h3/objects.md).
//! - [`physics_shapes`]: a physics model's (`phmo`) solid shapes as a
//!   collision model, for an object or item that has no `coll`.
//! - [`devices`]: Halo 3 machines and controls as Halo 2 `mach` and `ctrl`
//!   with the Halo 3 engine extension (docs/engine/sim-objects/devices.md).
//! - [`arsenal`]: weapons and equipment, with their projectiles and damage
//!   effects, as Halo 2 tags (docs/games/h3/weapons.md).
//! - [`glyphs`]: pickup glyphs for the weapons, drawn from their render
//!   models and markers (docs/platform/input/button-icons.md).
//! - [`hud`]: a `chdt` HUD as Halo 2 `nhdt` widgets (docs/games/h3/hud.md).
//! - [`scenario`]: a multiplayer scenario's BSPs, starts, netgame flags and
//!   items as a Halo 2 `scnr` (docs/games/h3/scenario.md).
//! - [`decals`]: the scenario's decals projected onto the structure's
//!   triangles, drawn by the decal family (docs/games/h3/decals.md).
//! - [`effect_scenery`]: an effect scenery (`efsc`) as a Halo 2 scenery with no
//!   model that attaches the converted effect (docs/games/h3/objects.md).
//! - [`ambient`]: leaf systems (`lswd`) and muffins (`mffn`), read and named
//!   as losses (docs/games/h3/objects.md, "Leaf systems and muffins").
//!
//! No game data is in this crate or its tests: the unit tests build invented
//! buffers and BSPs, and the disc tests (the disc tier) read `$H3_ISO`.
#![forbid(unsafe_code)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod acoustics;
pub mod ambient;
pub mod animation;
pub mod campaign_scripts;
pub mod characters;
pub mod arsenal;
pub mod atmosphere;
pub mod collision;
pub mod decals;
pub mod devices;
pub mod effect_scenery;
pub mod effects;
pub mod faces;
pub mod films;
pub mod flocks;
pub mod geometry;
pub mod glyphs;
pub mod hud;
pub mod lighting;
pub mod materials;
pub mod model;
pub mod object_water;
pub mod objects;
pub mod particles;
pub mod phantoms;
pub mod physics_shapes;
pub mod plants;
pub mod player_globals;
pub mod readback;
pub mod rebuild;
pub mod scenario;
pub mod shader;
pub mod sound_scenery;
pub mod structure;
pub mod textures;
pub mod vehicle_functions;
pub mod vehicles;
pub mod visibility;
pub mod water;

#[cfg(test)]
mod animation_tests;
#[cfg(test)]
mod characters_tests;
#[cfg(test)]
mod object_water_tests;
#[cfg(test)]
mod render_geometry_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod visibility_tests;

/// Why a conversion failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The Halo 3 map could not be read.
    #[error(transparent)]
    Map(#[from] h3_map::Error),
    /// A tag or resource is not as the conversion needs; the text names it.
    #[error("{0}")]
    Invalid(String),
    /// A vertex declaration, index buffer type or field value this
    /// conversion has no reading for.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// The library found a charged pickup where only an inert body can be exported.
    #[error("{0}: pickup needs an equipment role")]
    EquipmentRoleRequired(String),
    /// A Halo 1 conversion step the structure writer shares failed.
    #[error(transparent)]
    Convert(#[from] h1_convert::Error),
    /// The converted tag could not be laid out for the store.
    #[error(transparent)]
    Store(#[from] h1_store::Error),
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn invalid(s: impl Into<String>) -> Error {
    Error::Invalid(s.into())
}
#[cfg(test)]
mod night_reference;
