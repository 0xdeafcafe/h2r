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
    /// `evolved\`, `<store>/evolved/`.
    Evolved,
}

impl Game {
    /// Every game a store holds a folder for, in the order level entries
    /// are looked up: a stem several games hold is the first's.
    pub const ALL: [Game; 3] = [Game::Halo1, Game::Halo3, Game::Evolved];

    /// The prefix of every key of this game.
    pub const fn prefix(self) -> &'static str {
        match self {
            Game::Halo1 => "halo1\\",
            Game::Halo3 => "halo3\\",
            Game::Evolved => "evolved\\",
        }
    }

    /// The folder of the store's files for this game.
    pub const fn dir(self) -> &'static str {
        match self {
            Game::Halo1 => "halo1",
            Game::Halo3 => "halo3",
            Game::Evolved => "evolved",
        }
    }

    /// The game whose store folder is `dir` (`halo1`, `halo3`, `evolved`), any case.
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
            // Evolved tags in this store use the retail Halo 2 layout and behavior.
            Game::Evolved => tags::repo::TagFormat::Halo2,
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

/// What a level name asks for, however it is spelled (`--level`, a match
/// file's `map`, `h2 bots nav`): one reading for every resolver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapRef<'a> {
    /// A Halo 2 disc map: `halo2/<name>`.
    Disc(&'a str),
    /// A store level of a game: `halo1/<stem>`, `halo3/<stem>`, or its map
    /// file's name (`halo3_<stem>`, [`Game::map_name`]).
    Store(Game, &'a str),
    /// A bare name: the disc's or a store level's, whichever holds it. A
    /// name both hold is the resolver's error, naming the qualified
    /// choices.
    Bare(&'a str),
}

impl MapRef<'_> {
    /// The bare name, without its source.
    pub fn name(&self) -> &str {
        match self {
            MapRef::Disc(n) | MapRef::Bare(n) | MapRef::Store(_, n) => n,
        }
    }
}

/// Reads `name` (edge spaces and a `.map` ending ignored, any case of the
/// source) as a [`MapRef`]: `halo2/x` is the disc's `x`, `halo1/x` and
/// `halo3/x` (or `\`) the store's level, `halo1_x` and `halo3_x` the same
/// by its map file's name, anything else bare.
pub fn parse_map_ref(name: &str) -> MapRef<'_> {
    let n = name.trim();
    let n = match n.len().checked_sub(4).and_then(|at| n.get(at..)) {
        Some(tail) if tail.eq_ignore_ascii_case(".map") => &n[..n.len() - 4],
        _ => n,
    };
    if let Some((source, bare)) = n.split_once(['/', '\\'])
        && !bare.is_empty()
        && !bare.contains(['/', '\\'])
    {
        if source.eq_ignore_ascii_case("halo2") {
            return MapRef::Disc(bare);
        }
        if let Some(game) = Game::from_dir(source) {
            return MapRef::Store(game, bare);
        }
    }
    match split_map_name(n) {
        Some((game, bare)) => MapRef::Store(game, bare),
        None => MapRef::Bare(n),
    }
}

#[cfg(test)]
mod qualified_tests {
    use super::*;

    #[test]
    fn every_spelling_of_a_level_reads_the_same() {
        assert_eq!(parse_map_ref("halo2/beavercreek"), MapRef::Disc("beavercreek"));
        assert_eq!(parse_map_ref(" HALO1/beavercreek.map "), MapRef::Store(Game::Halo1, "beavercreek"));
        assert_eq!(parse_map_ref("halo3\\guardian"), MapRef::Store(Game::Halo3, "guardian"));
        assert_eq!(parse_map_ref("halo3_guardian"), MapRef::Store(Game::Halo3, "guardian"));
        assert_eq!(parse_map_ref("evolved/e10"), MapRef::Store(Game::Evolved, "e10"));
        assert_eq!(parse_map_ref("evolved_e10"), MapRef::Store(Game::Evolved, "e10"));
        assert_eq!(parse_map_ref("Halo1_a10.MAP"), MapRef::Store(Game::Halo1, "a10"));
        assert_eq!(parse_map_ref("beavercreek"), MapRef::Bare("beavercreek"));
        assert_eq!(parse_map_ref("halo4/x"), MapRef::Bare("halo4/x"));
        assert_eq!(parse_map_ref("halo1/a/b"), MapRef::Bare("halo1/a/b"));
        assert_eq!(parse_map_ref("halo2/x").name(), "x");
    }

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
