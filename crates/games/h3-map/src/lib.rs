//! Halo 3 (Xbox 360, retail) cache file reader: cache version 11, big-endian.
//!
//! A map is a `0x3000`-byte header and four sections (debug, resource, tag,
//! locale), each mapped to the file by its own offset mask. [`H3Map`] reads the
//! header, the tag index and the tag names; [`resource`] reads the `zone` tag's
//! resource table and the `play` tag's pages, and reads a page from the map or
//! from `shared.map`, `mainmenu.map` or `campaign.map`. [`disc`] opens a map
//! on the Xbox 360 disc image. [`campaign`] reads mission order, zone sets,
//! structure lighting associations and script roots without installing maps.
//!
//! [`def`] holds the typed tag definitions (text files in `src/defs/`) and
//! [`tag`] reads a tag through one into a tree of named values and writes it
//! back to the bytes it came from; `docs/games/h3/tags.md` has the details.
//! [`shader`] reads the compiled Xenos shaders of `pixl` and `vtsh` tags and
//! [`material`] takes a census of a material family
//! (`docs/games/h3/materials.md`). [`sound`] reads a `snd!` through the
//! `ugh!` gestalt to its permutations' bytes (`docs/games/h3/sound.md`).
//! [`level_info`] reads a level's menu data (names, descriptions, picture)
//! from the disc (`docs/games/h3/level-info.md`). [`locale`] reads the
//! language tables and the string lists that select their rows. [`biped`] reads the numbers Halo 3's biped step uses from a `bipd`, its
//! `hlmt` damage information and the `matg` player blocks
//! (`docs/games/h3/bipeds.md`). [`weapon`] reads the numbers Halo 3's weapon
//! kinds use from a `weap`, a `proj` and the `matg` grenade slots
//! (`docs/games/h3/weapon-sim.md`).
//!
//! No game data is in this crate or its tests: the tests build invented maps in
//! memory, and the tests on the owner's disc skip without it. See
//! `docs/games/h3/map-format.md` for the format.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod biped;
pub mod bitmap;
pub mod campaign;
pub mod def;
pub mod disc;
pub mod finder;
pub mod font;
mod header;
pub mod level_info;
pub mod locale;
mod map;
pub mod material;
pub mod mouth;
pub mod resource;
pub mod resource_index;
pub mod shader;
pub mod sound;
pub mod tag;
mod texel;
pub mod weapon;
pub mod xenos;
#[cfg(test)]
mod biped_tests;
#[cfg(test)]
mod level_info_tests;
#[cfg(test)]
mod locale_tests;
#[cfg(test)]
mod shader_tests;
#[cfg(test)]
mod sound_tests;
#[cfg(test)]
mod tag_tests;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod weapon_tests;

pub use header::{Header, MapType, NameTable, Section, SectionKind};
pub use map::{FourCc, Group, H3Map, TagEntry, TagId, string_index};
pub use tag::{Tag, Value};

/// A malformed, unsupported or unreadable Halo 3 cache file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The backing stream failed, or a page's Deflate stream is corrupt.
    #[error("map I/O: {0}")]
    Io(#[from] std::io::Error),
    /// A structural invariant was violated.
    #[error("invalid Halo 3 map: {0}")]
    Invalid(String),
    /// The cache version is not the retail Xbox 360 one this reader knows.
    #[error("unsupported cache: {0}")]
    Unsupported(String),
    /// The image has no pixels in the map: its resource row is blank, as the
    /// cache builder leaves a bitmap no content of the map loads (a render
    /// method option's default, an unplaced decal or decorator, an effect
    /// the map never plays; docs/games/h3/bitmaps.md, "Empty resource rows").
    #[error("no pixel data: {0}")]
    NoData(String),
    /// An audio definition with no usable sample bytes in the source.
    #[error("no sound samples: {0}")]
    NoSamples(String),
    /// An address or range falls outside the region it must be in.
    #[error("{what} range {offset:#x}+{size:#x} exceeds {limit:#x}")]
    Bounds {
        /// The range's purpose.
        what: &'static str,
        /// Requested offset or address.
        offset: u64,
        /// Requested byte count.
        size: u64,
        /// Exclusive upper bound.
        limit: u64,
    },
    /// No tag has this datum, or no tag matches a query.
    #[error("tag not found")]
    TagNotFound,
    /// A page read produced the wrong number of bytes, or names a map the
    /// caller did not supply.
    #[error("page: {0}")]
    Page(String),
    /// The disc has no such file, or is not an Xbox 360 disc.
    #[error("disc: {0}")]
    Disc(String),
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;
