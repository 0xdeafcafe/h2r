//! The Halo 1 side of the tag store (docs/games/h1/asset-store.md, "Tag
//! paths", "Sources and dedup").
//!
//! - [`bridge`]: a converted block tree as a stored tag.
//! - [`key`]: the `halo1\` path scheme.
//! - [`picture`]: a level's picture as a bitmap tag.
//! - [`finder`]: the Open level picker's finder for Halo 1's discs and map folders.
//! - [`sources`]: which maps are imported, and in what order.
//! - [`inputs`]: the inputs hash of a converted key.
//! - [`memo`]: the conversion memo, by source fingerprint.
//! - [`Converter`]: the import's converters, each with its own version.
//! - [`Store`]: tags put under the dedup rules, the index, level entries,
//!   named errors and the revision.
//!
//! Nothing here converts a tag and no game data is in it or its tests.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod bridge;
mod error;
pub mod finder;
pub mod inputs;
pub mod key;
pub mod memo;
pub mod picture;
pub mod shared_maps;
pub mod sources;
mod store;
mod versions;

pub use bridge::{Built, PAYLOAD_GROUPS, Refs, payload_of};
pub use error::{Error, Result};
pub use inputs::{Inputs, InputsHash};
pub use memo::{Fingerprint, Holds, MemoOut, Need};
pub use versions::Converter;
pub use level_store::away;
pub use level_store::{CLOUDS_FILE, LevelEntry, LevelInfo, MENU_PICTURE, PREVIEW_FILES, RallyPoint, View, WORLD_FILE, clouds_path, level_dir, preview_path, world_path};
pub use sources::{LevelKind, Plan, Skipped, Source, SourceKind};
pub use store::room::{Going, Weights};
pub use store::{Action, Held, IndexEntry, LEVEL_OWN, Outcome, RAW_GRACE, Recipe, SWEEP_GRACE, SourceInfo, Store, Swept, level_own};
