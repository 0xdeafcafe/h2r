//! The game folders, tag prefixes and level names used in the store.
use std::sync::RwLock;

use tags::repo::{TagFormat, TagKey};

static REGISTERED: RwLock<Vec<Game>> = RwLock::new(Vec::new());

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
    /// A guest descriptor supplied by an app.
    Registered(Descriptor),
}

/// Store addressing and tag layout for an app-registered guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Descriptor {
    dir: &'static str,
    prefix: &'static str,
    format: TagFormat,
    label: &'static str,
}

impl Game {
    /// The built-in descriptors, in lookup order.
    pub const ALL: [Game; 2] = [Game::Halo1, Game::Halo3];

    /// Describe a guest. The directory is a lowercase ASCII slug and
    /// the tag prefix is that same slug followed by a backslash.
    pub const fn new(
        dir: &'static str,
        prefix: &'static str,
        format: TagFormat,
        label: &'static str,
    ) -> Self {
        Self::Registered(Descriptor { dir, prefix, format, label })
    }

    /// Make the guest discoverable from store and map names. Apps call
    /// this before querying the store. A second identical call is harmless.
    ///
    /// Panics if the descriptor has an invalid or conflicting slug.
    pub fn register(game: Game) {
        let Self::Registered(descriptor) = game else { return };
        let dir = descriptor.dir;
        assert!(
            !dir.is_empty()
                && dir.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                && dir != "halo2"
                && descriptor.prefix.strip_suffix('\\') == Some(dir),
            "invalid store game descriptor: {game:?}",
        );
        let mut registered = REGISTERED.write().expect("store game registry poisoned");
        if let Some(other) = Self::ALL.into_iter().chain(registered.iter().copied())
            .find(|other| other.dir() == dir)
        {
            assert_eq!(other, game, "conflicting store game descriptor for {dir}");
            return;
        }
        registered.push(game);
    }

    /// Store games in lookup order. For a stem two games hold, the first
    /// wins. The built-ins retain their order and registered guests follow.
    pub fn all() -> Vec<Game> {
        let registered = REGISTERED.read().expect("store game registry poisoned");
        Self::ALL.into_iter().chain(registered.iter().copied()).collect()
    }

    fn find(matches: impl Fn(&Game) -> bool) -> Option<Game> {
        Self::ALL.into_iter().find(&matches).or_else(|| {
            REGISTERED.read().expect("store game registry poisoned").iter().copied().find(matches)
        })
    }

    /// The prefix of every key of this game.
    pub const fn prefix(self) -> &'static str {
        match self {
            Game::Halo1 => "halo1\\",
            Game::Halo3 => "halo3\\",
            Game::Registered(game) => game.prefix,
        }
    }

    /// The folder of the store's files for this game.
    pub const fn dir(self) -> &'static str {
        match self {
            Game::Halo1 => "halo1",
            Game::Halo3 => "halo3",
            Game::Registered(game) => game.dir,
        }
    }

    /// The game whose store folder is `dir`, any case.
    pub fn from_dir(dir: &str) -> Option<Game> {
        Self::find(|g| g.dir().eq_ignore_ascii_case(dir))
    }

    /// The game whose prefix owns the tag key.
    pub fn of_key(key: &TagKey) -> Option<Game> {
        Self::find(|g| g.owns(key))
    }

    /// The game's display name.
    pub const fn label(self) -> &'static str {
        match self {
            Game::Halo1 => "Halo 1",
            Game::Halo3 => "Halo 3",
            Game::Registered(game) => game.label,
        }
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
    pub const fn format(self) -> TagFormat {
        match self {
            Game::Halo1 => TagFormat::Halo1,
            Game::Halo3 => TagFormat::Halo3,
            Game::Registered(game) => game.format,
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
