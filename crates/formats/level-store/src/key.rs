//! The game folders, tag prefixes and level names used in the store.
use tags::repo::TagKey;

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
            Game::Halo1 => "halo1\\",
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
    /// the importer sets this when storing a tag.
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
