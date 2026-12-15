//! Halo 2 Vista and MCC cache containers: Halo 2 Vista (cache v8) and Halo 2 in The
//! Master Chief Collection (cache v13). No game data, no unsafe code.
//!
//! [`VistaMccMap::parse`] reads a whole file: the header, the tag index, the tag
//! names and the string ids, and gives tag data by address. An MCC file
//! stored compressed is inflated first ([`compress`]). [`build::VistaMccSet`]
//! lays a set of tags out as an image that reader takes back. Tag layouts
//! are not this crate's.
//!
//! See `docs/formats/map/vista-mcc-container.md` for each field's evidence.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

/// Lay a set of tags out as a Vista/MCC cache image.
pub mod build;
#[cfg(test)]
mod build_tests;
/// MCC's whole-file chunk compression.
pub mod compress;
mod header;
mod reader;
#[cfg(test)]
mod tests;

pub use header::{FLAG_COMPRESSED, FLAG_TOOL_BUILT, Fields, MCC, VistaMccHeader, VISTA, VISTA_BUILDS};
pub use map::{CacheType, Error, FourCC, Result, StringTableLocation, TagGroup, TagId};
pub use reader::{VistaMccMap, VistaMccTag, vista_mcc_xor};

/// Which Vista/MCC engine a cache file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VistaMccKind {
    /// Halo 2 Vista: cache v8 with a `110xx…main` build string.
    Vista,
    /// Halo 2 in The Master Chief Collection: cache v13.
    Mcc,
}

impl VistaMccKind {
    /// The header layout.
    pub fn fields(self) -> &'static Fields {
        match self {
            Self::Vista => &VISTA,
            Self::Mcc => &MCC,
        }
    }
    /// The first index slot that names a tag of the shared map rather than
    /// one of this file's.
    pub fn shared_base(self) -> usize {
        match self {
            Self::Vista => 10_000,
            Self::Mcc => 17_000,
        }
    }
    /// What file regions are aligned to.
    pub fn region_align(self) -> u32 {
        match self {
            Self::Vista => 0x200,
            Self::Mcc => 0x80,
        }
    }
    /// The name a person reads.
    pub fn label(self) -> &'static str {
        match self {
            Self::Vista => "Halo 2 Vista",
            Self::Mcc => "Halo 2 (MCC)",
        }
    }
}

impl std::fmt::Display for VistaMccKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}
