//! Levels of the tag store, opened as the game opens them (docs/apps/studio/frame.md,
//! "Opening a level"; docs/dev/multi-game.md, "Level sources").
//!
//! `h2 import halo3` writes each level's entry under `<data>/tags/halo3/levels/`
//! and its tags into the store. The game builds the level on load, from the
//! store, into a Halo 2 map image (`workspace::level_sandbox`, served by
//! `vfs::level_map`). Studio opens its seekable reader through [`StoreLevels`]
//! and reads the ranges it needs, so the scenario view, placements,
//! Tags and Environment need nothing of their own for the game.
//!
//! [`StoreLevels`] is the seam: the window uses [`FromStore`] (boot's builder,
//! the one the game runs), a test gives an invented one. Which game a level
//! belongs to is the store's folder ([`h1_store::key::Game`]); nothing here
//! reads a game's own map format.
use std::path::Path;

use cmd_import::Kind;
use h1_store::key::Game;
use scenario_edit::MapSource;
use tags::repo::{MapSet, StoreFile};

/// Use the archive only for an extracted disc entry with a current stamp.
/// Opening another disc, a custom file or a stale extraction keeps the
/// selected source. No package or sandbox layers belong on this base.
pub(super) fn disc_source(root: &Path, source: MapSource, name: &str) -> Result<MapSource, String> {
    let Some((base, len)) = source.region else { return Ok(source) };
    if source.bytes.is_some() || source.shared.is_some() || !StoreFile::exists(root, name) {
        return Ok(source);
    }
    let disc = tag_repo_build::compile::DiscMap {
        stem: name.to_owned(),
        path: source.path.clone(),
        base,
        len,
        set: MapSet::Disc,
    };
    let Some(hash) = disc.stamped_hash(root) else { return Ok(source) };
    let file = StoreFile::open(root, name).map_err(|e| format!("opening the extracted map: {e}"))?;
    if file.len() != len || file.file_hash() != hash {
        return Ok(source);
    }
    Ok(source.with_store(file))
}

/// The store's levels, as Studio needs them.
pub trait StoreLevels: Send + Sync {
    /// Whether the store at `data_root` holds `game`'s level `stem`.
    fn holds(&self, data_root: &Path, game: Game, stem: &str) -> bool;
    /// The level's Halo 2 map file as the game would load it, built when
    /// the store has none. `Err` is one plain line.
    fn store_file(&self, data_root: &Path, game: Game, stem: &str) -> Result<StoreFile, String>;
}

/// The game's own builder (`boot::store_status::level_store_file`), over the
/// store the import filled.
pub struct FromStore;

impl StoreLevels for FromStore {
    fn holds(&self, data_root: &Path, game: Game, stem: &str) -> bool {
        content::store::tags_root(data_root)
            .join(game.dir())
            .join("levels")
            .join(format!("{stem}.toml"))
            .is_file()
    }

    fn store_file(&self, data_root: &Path, game: Game, stem: &str) -> Result<StoreFile, String> {
        let (set, _) = boot::packages::baked();
        boot::store_status::level_store_file(data_root, &set, &game.map_name(stem))
    }
}

/// The store folder a source kind's levels open from; `None` for a kind
/// whose maps Studio reads from the source itself.
pub fn store_game(kind: Kind) -> Option<Game> {
    match kind {
        Kind::Halo3Xbox | Kind::Halo3XboxDlc => Some(Game::Halo3),
        _ => None,
    }
}

/// The game's name in the notices.
pub fn label(game: Game) -> &'static str {
    match game {
        Game::Halo1 => "Halo 1",
        Game::Halo3 => "Halo 3",
        Game::Evolved => "Campaign Evolved",
    }
}

/// What a level opened from the store says about editing, in plain words.
pub fn read_only_note(game: Game, stem: &str) -> String {
    format!(
        "{} {stem} opened from the imported store. Editing works; Save writes a new package, never the store.",
        label(game)
    )
}

#[cfg(test)]
#[path = "store_levels_tests.rs"]
mod tests;
