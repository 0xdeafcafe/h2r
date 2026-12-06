//! Which game's format each tag of the loaded map is in
//! (docs/rewrites/sim-tags/tag-store.md, "Source formats").
//!
//! A converted Halo 1 or Halo 3 tag keeps its Halo 2 group and carries a
//! format marker (`tags::repo::TagFormat`). The image a store level is
//! built into has a side table of them by datum (the image entry's
//! `formats`); the game installs the loaded map's table at each game start
//! ([`install`]), and a reader asks a tag's format by datum ([`of`]) to pick
//! that game's behaviour. A map served from its own file (a disc map) has
//! no table: every tag is Halo 2's.

pub use tags::repo::{FormatTable, TagFormat};

use std::sync::RwLock;

static TABLE: RwLock<FormatTable> = RwLock::new(FormatTable::new());

/// Makes `table` the loaded map's: what [`of`] answers until the next
/// install. An empty table makes every tag Halo 2's.
pub fn install(table: FormatTable) {
    *TABLE.write().unwrap_or_else(|e| e.into_inner()) = table;
}

/// The format of the loaded map's tag `datum` (the full salted datum).
pub fn of(datum: u32) -> TagFormat {
    TABLE.read().unwrap_or_else(|e| e.into_inner()).of(datum)
}

/// Tags of the loaded map in another game's format.
pub fn len() -> usize {
    TABLE.read().unwrap_or_else(|e| e.into_inner()).len()
}
