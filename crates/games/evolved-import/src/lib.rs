//! Campaign Evolved geometry into playable store tags.
//! See docs/games/evolved/import.md.
#![forbid(unsafe_code)]

mod geometry;
mod scenario;
pub mod source;
mod writer;

pub use geometry::{
    BspGeometry, LevelGeometry, MaterialGeometry, e10_scenario_preview, e10_stand_in,
};
pub use writer::{ImportReport, import_e10, import_e10_with_scenario};

use level_store::key::Game;
use tags::repo::TagFormat;

const GAME: Game = Game::new("evolved", "evolved\\", TagFormat::Halo2, "Campaign Evolved");

/// Store identity of a converted Campaign Evolved level.
pub const fn game() -> Game {
    GAME
}

/// Register the game's store namespace in an app that opens imported levels.
pub fn register() {
    Game::register(GAME);
}
