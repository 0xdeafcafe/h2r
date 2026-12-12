use tags::repo::TagKey;

use crate::key::Game;

/// What can go wrong keeping the Halo 1 store.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file under the store failed.
    #[error("store I/O: {0}")]
    Io(#[from] std::io::Error),
    /// The tag repository refused.
    #[error(transparent)]
    Repo(#[from] tags::repo::Error),
    /// A map could not be read.
    #[error(transparent)]
    Map(#[from] h1_map::Error),
    /// A store file is malformed.
    #[error("{file}: {why}")]
    Corrupt {
        /// The file, relative to the store.
        file: String,
        /// What is wrong.
        why: String,
    },
    /// A path that is not a Halo 1 tag path.
    #[error("bad tag path {path:?}: {why}")]
    BadPath {
        /// The path as given.
        path: String,
        /// What is wrong.
        why: &'static str,
    },
    /// A converted tag has something a stored tag cannot hold.
    #[error("{key}: {what} cannot be stored")]
    Unsupported {
        /// The tag.
        key: TagKey,
        /// What it holds.
        what: String,
    },
    /// A converted tag names a datum no key stands for.
    #[error("{key}: datum {datum:#x} is not a key the converter named")]
    Unresolved {
        /// The tag.
        key: TagKey,
        /// The datum.
        datum: u32,
    },
    /// A tag handed to the store carries another game's format marker.
    #[error("{key} is marked as a {format} tag; the {} store holds {} tags", game.dir(), game.format())]
    Format {
        /// The tag.
        key: TagKey,
        /// Its marker.
        format: tags::repo::TagFormat,
        /// The store's game.
        game: Game,
    },
    /// A tag handed to the store is not under its game's prefix.
    #[error("{key} is not a {} key", game.prefix())]
    NotOwn {
        /// The store's game.
        game: Game,
        /// The key.
        key: TagKey,
    },
    /// No converter handles the tag.
    #[error("map {map}: no converter handles {key}")]
    Unhandled {
        /// The level (map stem).
        map: String,
        /// The tag.
        key: TagKey,
    },
    /// A level entry was refused: tags its closure names are not in the store.
    #[error("map {map}: not entered, {n} tag(s) of its closure are missing, first {first} (named by {by})", n = .keys.len(), first = .keys[0].0, by = .keys[0].1)]
    Missing {
        /// The level (map stem).
        map: String,
        /// Missing keys, each with the tag naming it.
        keys: Vec<(TagKey, TagKey)>,
    },
    /// A level entry was refused: its closure reaches tags that errored.
    #[error("map {map}: not entered, its closure reaches {n} errored tag(s), first {first}", n = .keys.len(), first = .keys[0])]
    Errored {
        /// The level (map stem).
        map: String,
        /// The errored keys reached.
        keys: Vec<TagKey>,
    },
    /// A level entry was refused: its closure reaches a stored Halo 1 tag of
    /// a group a build reads a payload from ([`crate::PAYLOAD_GROUPS`]) in
    /// the copy the level names, and that copy has none
    /// ([`crate::payload_of`]); the build would refuse it at load.
    #[error("map {map}: not entered, {n} stored tag(s) of its closure have no payload to build from, first {first}", n = .keys.len(), first = .keys[0])]
    NoPayload {
        /// The level (map stem).
        map: String,
        /// The keys whose copy the level reads has no payload.
        keys: Vec<TagKey>,
    },
    /// A level's scenario is not in the store.
    #[error("map {map}: scenario {key} is not in the store")]
    NoScenario {
        /// The level (map stem).
        map: String,
        /// The scenario key.
        key: TagKey,
    },
    /// The disc lacks a campaign map.
    #[error("disc has no campaign map {0}")]
    NoCampaignMap(String),
    /// A Custom Edition file is not a Custom Edition map.
    #[error("{file}: cache version {version:#x} is not Custom Edition (0x261)")]
    NotCustomEdition {
        /// File name.
        file: String,
        /// Its cache version.
        version: u32,
    },
    /// Two Custom Edition files have the same stem.
    #[error("{a} and {b} are both level {stem}: rename one")]
    DuplicateStem {
        /// The shared stem.
        stem: String,
        /// One file.
        a: String,
        /// The other.
        b: String,
    },
    /// No folder holds the resource maps a Custom Edition map's tags use.
    #[error("{file}: needs {needs} in one folder; none has them (looked in {dirs})")]
    NoResourceMaps {
        /// The map's file name.
        file: String,
        /// Each resource map it needs, with how many tags it holds.
        needs: String,
        /// The folders looked in, its own first.
        dirs: String,
    },
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

impl From<level_store::Error> for Error {
    fn from(level_store::Error::Corrupt { file, why }: level_store::Error) -> Self {
        Self::Corrupt { file, why }
    }
}
