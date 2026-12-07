//! Where the levels Studio can open come from (docs/dev/multi-game.md,
//! "Level sources"; docs/apps/studio/frame.md, "Controls").
//!
//! The host gathers [`Facts`] about a folder of discs and maps (what each
//! image's title and layout are, each map's header bytes) without knowing
//! a game. Each game's crate registers a [`Finder`] that claims what its
//! game owns by those facts (rule 5: by content, never by a file name) and
//! names it a [`Found`] source: its game, its edition, its path and its
//! levels with their [`Mode`]. Studio lists the registry's sources; it
//! names no game.
//!
//! - [`Facts::gather`]: read a folder and its immediate subfolders.
//! - [`Registry`]: the finders; [`Registry::find`] runs them over facts.
//! - [`host`]: Halo 2's own finder (the host game).
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::path::{Path, PathBuf};

pub mod facts;
pub mod host;

pub use facts::{Disc, Facts, Layout, MapDir, MapFile};

/// A game as the picker's tabs and labels name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameInfo {
    /// Stable key (`halo1`).
    pub key: &'static str,
    /// What the user sees (`Halo 1`).
    pub label: &'static str,
    /// Tab order, lowest first.
    pub order: u8,
}

/// What a level is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// A campaign mission.
    Campaign,
    /// A multiplayer map.
    Multiplayer,
    /// A shared cache or menu map: not a level to play.
    Shared,
}

impl Mode {
    /// Stable key for the agent API.
    pub fn key(self) -> &'static str {
        match self {
            Self::Campaign => "campaign",
            Self::Multiplayer => "multiplayer",
            Self::Shared => "shared",
        }
    }

    /// What the picker's group label says.
    pub fn label(self) -> &'static str {
        match self {
            Self::Campaign => "Campaign",
            Self::Multiplayer => "Multiplayer",
            Self::Shared => "Shared / UI",
        }
    }
}

/// One level a source holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// The map file's stem, lower case.
    pub stem: String,
    /// Its kind.
    pub mode: Mode,
}

/// One source a finder named: a disc image or a folder of maps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The game's key ([`GameInfo::key`]).
    pub game: &'static str,
    /// The source's kind, stable across runs (`halo1-xbox`, `ce`); the
    /// installer and the agent API use it.
    pub slug: &'static str,
    /// The edition or origin as the picker groups it (`Xbox`, `PC`,
    /// `Custom Edition`, `Map pack`).
    pub edition: &'static str,
    /// The disc image, or the folder of maps.
    pub path: PathBuf,
    /// Its levels, sorted by stem.
    pub levels: Vec<Level>,
}

/// A game's finder: claims the facts its game owns.
pub trait Finder: Send + Sync {
    /// The game it finds.
    fn game(&self) -> GameInfo;
    /// The sources in `facts` this game owns, in any order.
    fn find(&self, facts: &Facts) -> Vec<Found>;
    /// The picture of level `stem` of `source`, as the encoded PNG or JPEG
    /// bytes the game's own files give it, read at run time from the
    /// user's disc, folder or store (`data` is the data root). `None` when
    /// the game has none; nothing stands in. Only called for a source of
    /// this game, off the UI thread.
    fn picture(&self, _source: &Found, _stem: &str, _data: &Path) -> Option<Vec<u8>> {
        None
    }
}

/// The finders, in registration order.
#[derive(Default)]
pub struct Registry(Vec<Box<dyn Finder>>);

impl Registry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a game's finder.
    pub fn register(&mut self, finder: Box<dyn Finder>) {
        self.0.push(finder);
    }

    /// The picture of `stem` of `source` from its game's finder.
    pub fn picture(&self, source: &Found, stem: &str, data: &Path) -> Option<Vec<u8>> {
        self.0.iter().filter(|f| f.game().key == source.game).find_map(|f| f.picture(source, stem, data))
    }

    /// The registered games, in tab order.
    pub fn games(&self) -> Vec<GameInfo> {
        let mut games: Vec<GameInfo> = self.0.iter().map(|f| f.game()).collect();
        games.sort_by_key(|g| (g.order, g.key));
        games.dedup_by_key(|g| g.key);
        games
    }

    /// Every source of every finder, sorted by game order, then
    /// [`edition_rank`], then slug, then path.
    pub fn find(&self, facts: &Facts) -> Vec<Found> {
        let games = self.games();
        let order = |key: &str| games.iter().position(|g| g.key == key).unwrap_or(usize::MAX);
        let mut out: Vec<Found> = self.0.iter().flat_map(|f| f.find(facts)).collect();
        out.sort_by(|a, b| {
            (order(a.game), edition_rank(a.edition), a.slug, &a.path).cmp(&(order(b.game), edition_rank(b.edition), b.slug, &b.path))
        });
        out
    }
}

/// The editions the picker knows, in the order it lists them: the console
/// discs first, then the maps on a PC. An edition not here sorts last.
pub const EDITIONS: [&str; 6] = ["Xbox", "Xbox 360", "Map pack", "Xbox DLC", "PC", "Custom Edition"];

/// Where an edition sorts ([`EDITIONS`]).
pub fn edition_rank(edition: &str) -> usize {
    EDITIONS.iter().position(|e| *e == edition).unwrap_or(EDITIONS.len())
}

/// The lower-case stem of a map path.
pub fn stem_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// A registry with Halo 2's finder only: the host game. Apps add each
/// other game's own (`<game>_<role>::register`).
pub fn host_registry() -> Registry {
    let mut r = Registry::new();
    host::register(&mut r);
    r
}

#[cfg(test)]
mod tests;
