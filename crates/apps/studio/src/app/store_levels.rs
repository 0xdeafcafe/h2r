//! Levels of the tag store, opened as the game opens them (docs/apps/studio/frame.md,
//! "Opening a level"; docs/dev/multi-game.md, "Level sources").
//!
//! `h2 import halo3` writes each level's entry under `<data>/tags/halo3/levels/`
//! and its tags into the store. The game builds the level on load, from the
//! store, into a Halo 2 map image (`workspace::level_sandbox`, served by
//! `vfs::level_map`). Studio asks for the same image through [`StoreLevels`]
//! and reads it as it reads any Halo 2 map, so the scenario view, placements,
//! Tags and Environment need nothing of their own for the game.
//!
//! [`StoreLevels`] is the seam: the window uses [`FromStore`] (boot's builder,
//! the one the game runs), a test gives an invented one. Which game a level
//! belongs to is the store's folder ([`h1_store::key::Game`]); nothing here
//! reads a game's own map format.
use std::path::Path;

use cmd_import::Kind;
use h1_store::key::Game;

/// The store's levels, as Studio needs them.
pub trait StoreLevels: Send + Sync {
    /// Whether the store at `data_root` holds `game`'s level `stem`.
    fn holds(&self, data_root: &Path, game: Game, stem: &str) -> bool;
    /// The level's Halo 2 map file as the game would load it, built when
    /// the store has none. `Err` is one plain line.
    fn map_bytes(&self, data_root: &Path, game: Game, stem: &str) -> Result<Vec<u8>, String>;
}

/// The game's own builder (`boot::store_status::level_map_bytes`), over the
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

    fn map_bytes(&self, data_root: &Path, game: Game, stem: &str) -> Result<Vec<u8>, String> {
        let (set, _) = boot::packages::baked();
        boot::store_status::level_map_bytes(data_root, &set, &game.map_name(stem))
    }
}

/// The store folder a source kind's levels open from; `None` for a kind
/// whose maps Studio reads from the source itself.
pub fn store_game(kind: Kind) -> Option<Game> {
    match kind {
        Kind::Halo3Xbox => Some(Game::Halo3),
        _ => None,
    }
}

/// The game's name in the notices.
pub fn label(game: Game) -> &'static str {
    match game {
        Game::Halo1 => "Halo 1",
        Game::Halo3 => "Halo 3",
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
