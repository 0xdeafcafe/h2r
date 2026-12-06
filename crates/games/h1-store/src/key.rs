//! Keys of the `halo1\` prefix ("Tag paths").
//!
//! Halo 1 tag paths are case-insensitive, so a key holds the path lower
//! case: [`key`] and [`part`] fold it, in this one place. The path as the
//! source map spells it stays with the caller, for display.

use map::FourCC;
use tags::repo::TagKey;

use crate::{Error, Result};

/// The prefix of every Halo 1 key.
pub const PREFIX: &str = "halo1\\";

/// The game whose tags a store holds under a key prefix and a folder of its
/// own (`<store>/<dir>/`): the prefix of own keys, and what the bridge does
/// not file as a Halo 2 template.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Game {
    /// `halo1\`, `<store>/halo1/`.
    #[default]
    Halo1,
    /// `halo3\`, `<store>/halo3/`.
    Halo3,
}

impl Game {
    /// Every game a store holds a folder for, in the order level entries
    /// are looked up: a stem two games hold is the first's.
    pub const ALL: [Game; 2] = [Game::Halo1, Game::Halo3];

    /// The prefix of every key of this game.
    pub const fn prefix(self) -> &'static str {
        match self {
            Game::Halo1 => PREFIX,
            Game::Halo3 => "halo3\\",
        }
    }

    /// The folder of the store's files for this game.
    pub const fn dir(self) -> &'static str {
        match self {
            Game::Halo1 => "halo1",
            Game::Halo3 => "halo3",
        }
    }

    /// The game whose store folder is `dir` (`halo1`, `halo3`), any case.
    pub fn from_dir(dir: &str) -> Option<Game> {
        Game::ALL.into_iter().find(|g| g.dir().eq_ignore_ascii_case(dir))
    }

    /// The name of this game's multiplayer level `stem` as a map file:
    /// the game's folder and the stem (`halo3_zanzibar`). Halo 2's own
    /// maps have no prefix, so no level of another game takes a Halo 2
    /// map's name (docs/games/h1/asset-store.md, "Map names").
    pub fn map_name(self, stem: &str) -> String {
        format!("{}_{stem}", self.dir())
    }

    /// Whether `key` is under this game's prefix.
    pub fn owns(self, key: &TagKey) -> bool {
        key.path.starts_with(self.prefix())
    }

    /// The format marker every tag of this game's store carries
    /// (`tags::repo::TagFormat`; docs/formats/tags/source-formats.md):
    /// [`crate::Store::put`] and [`crate::Built::new_in`] set it.
    pub const fn format(self) -> tags::repo::TagFormat {
        match self {
            Game::Halo1 => tags::repo::TagFormat::Halo1,
            Game::Halo3 => tags::repo::TagFormat::Halo3,
        }
    }
}

/// The game and bare stem a map file's name carries ([`Game::map_name`]:
/// `halo3_zanzibar`, any case). `None` for a name with no game's prefix.
pub fn split_map_name(name: &str) -> Option<(Game, &str)> {
    let (dir, bare) = name.split_once('_')?;
    if bare.is_empty() {
        return None;
    }
    Some((Game::from_dir(dir)?, bare))
}

/// A level stem qualified by the game whose store folder holds its entry
/// (`halo1/beavercreek`; a backslash splits too): the game and the bare stem.
/// `None` for a bare stem or an unknown game.
pub fn split_qualified(stem: &str) -> Option<(Game, &str)> {
    let (dir, bare) = stem.split_once(['/', '\\'])?;
    if bare.is_empty() || bare.contains(['/', '\\']) {
        return None;
    }
    Some((Game::from_dir(dir)?, bare))
}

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

#[cfg(test)]
mod qualified_tests {
    use super::*;

    #[test]
    fn a_qualified_stem_names_its_game_folder() {
        assert_eq!(split_qualified("halo1/beavercreek"), Some((Game::Halo1, "beavercreek")));
        assert_eq!(split_qualified("Halo3\\guardian"), Some((Game::Halo3, "guardian")));
        assert_eq!(split_qualified("beavercreek"), None);
        assert_eq!(split_qualified("halo2/beavercreek"), None);
        assert_eq!(split_qualified("halo1/"), None);
        assert_eq!(split_qualified("halo1/a/b"), None);
    }
}
