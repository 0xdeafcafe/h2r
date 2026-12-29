//! Reviewed Halo 2 retail Xbox tag definitions, generated fixed-record codecs,
//! and owned domain types. No community XML or game data is a build input.
//!
//! The five supported groups validate reviewed fields; opaque header spans are
//! preserved without claiming validation of their internal pointers. Only
//! bitmap image/sequence/sprite records are decoded recursively in this stage.
//! Localized text and compiled `unic` lists have a separate decoder in
//! [`localization`]. Unknown nested records remain opaque; see
//! `docs/formats/map/map-format.md` for evidence. Lighting and atmosphere have a separate
//! decoder in [`lighting`], extending the shared [`structure`] lightmap reader.
#![forbid(unsafe_code)]

pub mod engine_markers;
/// Little-endian slice readers and writers shared by the tag decoders and tools.
pub mod bytes;
/// Exporting a cache for another engine: what this one added is taken out.
pub mod cache_export;
/// The effects family (`effe`, `prt3`, `pmov`, ...); see `docs/formats/tags/effects.md`.
pub mod effects;
/// Facet readers a game registers (a vehicle's own drive points), in
/// neutral terms; see `docs/dev/cross-game-data.md`.
pub mod facets;
/// Reviewed edits using the lossless cache writer.
pub mod edit;
/// Relocatable block trees for the whole-cache builder (`map::build`).
pub mod rebuild;
/// A new `bitm` from RGBA pixels, shaped like an existing one.
pub mod rgba_bitmap;
/// A `bitm` taken apart into its records and laid out again with images or
/// sequences added, for a save that moves the tag.
pub mod bitmap_grow;
/// A bitmap image's pixels between the Xbox cache form and the Halo 2 PC
/// forms (Vista, MCC); see `docs/formats/tags/vista-mcc-bitmaps.md`.
pub mod vista_mcc_bitmap;
/// The main menu's level lists (multiplayer maps and campaign levels) in
/// the globals tag: names, descriptions, pictures.
pub mod ui_levels;
/// Typed tag definitions: every field named or an explicit unknown span;
/// see `docs/formats/tags/tag-definitions.md`.
pub mod defs;
/// Typed Rust structs generated from the definitions, for `sim-tags`
/// (`docs/engine/sim-tags/tag-store.md`).
pub mod rustgen;
/// Tag layout schemas inferred from retail maps; relocation of any tag.
pub mod schema;
/// Every group's fields, labelled and typed, for editors: the schema's
/// structure merged with the definitions' names.
pub mod registry;
/// The loose tag repository: one position-independent file per tag, extracted
/// from retail maps and built back into maps; see `docs/formats/tags/tag-repo.md`.
pub mod repo;
pub mod wire;
/// Object collision and physics models (`coll`, `phmo`); see `docs/formats/tags/collision.md`.
pub mod collision;
/// A level's plants: the decorator cache of a structure BSP.
pub mod decorators;
/// A level's decals, in its scenario and in its structures.
pub mod decal_rows;
/// Sound tags (`snd!`, `ugh!`); self-contained, see `docs/formats/tags/sound.md`.
pub mod sound;
/// User-interface tags (`wgit`, `wgtz`, `wigl`, `skin`); self-contained, see `docs/formats/tags/ui.md`.
pub mod ui;
/// Animation graphs (`jmad`) and their compressed frame data; see `docs/formats/tags/animation.md`.
pub mod anim;
/// Sparse keys for a decoded clip: the animation editor's key reduction; see `docs/apps/studio/studio-redesign.md`.
pub mod anim_keys;
/// How far a clip moves the object that plays it; see `docs/formats/tags/animation.md`.
pub mod anim_move;
pub mod anim_sample;
/// The `jmad` animation encoder (codecs 1, 3 and 8); see `docs/formats/tags/animation.md`.
pub mod anim_write;
/// A `jmad` between its Xbox cache form and the Halo 2 PC form; see
/// `docs/formats/tags/animation.md`, "Vista/MCC form".
pub mod vista_mcc_anim;
/// Object family (`obje` subtypes, `hlmt`, `itmc`, `vehc`); see `docs/formats/tags/objects.md`.
pub mod object;
pub mod order_areas;
/// Shader instances, templates and passes (`shad`, `stem`, `spas`); see
/// `docs/formats/tags/shader-instances.md`.
pub mod shader;
pub mod scope_zoom;
pub mod weapon_hud;
/// View-relative group fitting for converted `nhdt` widgets. The high
/// byte of the bitmap or text flags (+0x1e) carries the fit, independent
/// of the retail corner used to lay out the widget in the 4:3 frame.
pub mod hud_fit {
    pub const MASK: u16 = 0xff00;
    pub const TOP: u16 = 0xa100;
    pub const CENTRE: u16 = 0xa200;
    pub const BOTTOM: u16 = 0xa300;
}
/// The digit widget: a HUD bitmap widget drawing one decimal digit of its
/// first input as a sprite; see `docs/engine/native-render/ui/native-hud-overlay.md`.
pub mod hud_digit;

/// Marks converted variable-speed H1 projectiles in the numerically
/// zero guidance scalar at +0x198 (H2 tests it against zero at 0xf88df).
pub const H1_PROJECTILE_VELOCITY_CURVE: u32 = (-0.0_f32).to_bits();
/// Lightmap, sky and atmosphere tags; see `docs/formats/tags/lighting.md`.
pub mod lighting;
/// A level's baked light in another colour, written where it lies.
pub mod relight;
/// The light state a lightmap bake depends on, as named parts for the
/// state hash (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install").
pub mod bake_lights;
#[cfg(test)]
mod lighting_tests;
pub mod records {
    include!(concat!(env!("OUT_DIR"), "/records.rs"));
}
// Localized text decoding is isolated from the generated tag codecs.
pub mod localization;
/// Which words are drawn while a screen is looked at outside the game.
pub mod say;
pub use localization::{Language, Localization, Unic};
pub use wire::{StringId, StringIdParts};

mod decode;
pub use decode::*;
// ---- geometry sections: render models, structure BSPs, lightmaps -----------
// `geometry` is the one section decoder (block info, raw block, fixups,
// parts, indices, vertex streams), driven by a per-owner `SectionLayout`.
// `model` reads `mode` tags, `structure` reads `sbsp`/`ltmp` render blocks.
// Provenance: docs/formats/map/map-format.md ("Render-model geometry") and
// docs/formats/tags/structure-bsp.md.
pub mod geometry;
/// The section encoder, the decoder's inverse (docs/tools/mesh-edit/modeling-targets.md).
pub mod geometry_write;
/// Vertex streams between the Xbox and Halo 2 Vista forms (docs/formats/tags/vista-mcc-geometry.md).
pub mod vista_mcc_geometry;
pub mod model;
/// A loose `mode` tag of a store read into triangles and markers, with no map open.
pub mod model_loose;
/// The open water of a structure BSP (docs/engine/native-render/water.md, "The open sea").
pub mod ocean;
pub mod structure;
#[cfg(test)]
mod structure_tests;
// ---- end geometry sections -------------------------------------------------
// AI pathfinding data in structure BSPs: docs/formats/tags/pathfinding.md.
pub mod pathfinding;
#[cfg(test)]
mod pathfinding_tests;

/// A malformed or unsupported record, with context added at field boundaries.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Map(#[from] map::Error),
    #[error("reading raw at {offset:#x}, {size:#x} bytes: {source}")]
    RawRead {
        offset: u32,
        size: u64,
        #[source]
        source: map::Error,
    },
    #[error("record is {actual} bytes, expected exactly {expected}")]
    RecordSize { actual: usize, expected: usize },
    #[error("invalid tag: {0}")]
    Invalid(&'static str),
    #[error("unsupported tag group {0}")]
    UnsupportedGroup(map::FourCC),
    #[error("nonempty block {0} has no reviewed element layout")]
    UnsupportedBlock(&'static str),
    #[error("{record}.{field}: {source}")]
    Field {
        record: &'static str,
        field: &'static str,
        #[source]
        source: Box<Error>,
    },
    /// A decode followed more data than its source holds (aliased blocks
    /// counted every time they are followed).
    #[error("decoded {kind} exceed the budget of {limit}")]
    Budget { kind: &'static str, limit: u64 },
    #[error("section {index}: {source}")]
    Section {
        index: usize,
        #[source]
        source: Box<Error>,
    },
    /// A vertex stream type with no settled form on the other platform
    /// (docs/formats/tags/vista-mcc-geometry.md).
    #[error("{platform} vertex type {type_id:#04x} (stride {stride}) has no settled conversion")]
    VertexType {
        platform: &'static str,
        type_id: u8,
        stride: u8,
    },
    #[error("range {address:#x} + {size:#x} is outside this tag's payload")]
    Bounds { address: u32, size: u64 },
    #[error("resource file {0:?} size was not supplied")]
    MissingResource(map::ResourceFile),
    #[error("resource {file:?} range {offset:#x}+{size:#x} exceeds file length {length:#x}")]
    ResourceBounds {
        file: map::ResourceFile,
        offset: u32,
        size: u32,
        length: u64,
    },
}
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod anim_keys_tests;
#[cfg(test)]
mod anim_tests;
#[cfg(test)]
mod anim_write_tests;
#[cfg(test)]
mod vista_mcc_anim_tests;
