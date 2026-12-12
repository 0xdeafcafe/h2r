//! Keys of the `halo1\` prefix ("Tag paths").
//!
//! Halo 1 tag paths are case-insensitive, so a key holds the path lower
//! case: [`key`] and [`part`] fold it, in this one place. The path as the
//! source map spells it stays with the caller, for display.

use map::FourCC;
use tags::repo::TagKey;

use crate::{Error, Result};

pub use level_store::key::{Game, split_map_name, split_qualified};

/// The prefix of every Halo 1 key.
pub const PREFIX: &str = Game::Halo1.prefix();

/// The key of Halo 1 tag `path` converted to Halo 2 group `group`.
pub fn key(group: FourCC, path: &str) -> Result<TagKey> {
    check(path)?;
    Ok(TagKey::new(
        group,
        format!("{PREFIX}{}", path.to_ascii_lowercase()),
    ))
}

/// The key of one of several tags of one group a source tag gives:
/// `halo1\<path>\<part>`.
pub fn part(group: FourCC, path: &str, part: &str) -> Result<TagKey> {
    check(path)?;
    check(part)?;
    Ok(TagKey::new(
        group,
        format!("{PREFIX}{}\\{}", path.to_ascii_lowercase(), part.to_ascii_lowercase()),
    ))
}

/// Whether the key is under `halo1\`.
pub fn is_halo1(key: &TagKey) -> bool {
    key.path.starts_with(PREFIX)
}

/// The Halo 1 path of a `halo1\` key.
pub fn source_path(key: &TagKey) -> Option<&str> {
    key.path.strip_prefix(PREFIX)
}

fn check(path: &str) -> Result<()> {
    let bad = |why| {
        Err(Error::BadPath {
            path: path.into(),
            why,
        })
    };
    if path.is_empty() {
        return bad("empty");
    }
    if path.to_ascii_lowercase().starts_with(PREFIX) {
        return bad("already has the halo1\\ prefix");
    }
    if path.contains(['/', '\t', '\n']) {
        return bad("separators are backslashes; no tabs or newlines");
    }
    if path.split('\\').any(|p| p.is_empty() || p == "." || p == "..") {
        return bad("empty or dot segment");
    }
    Ok(())
}
