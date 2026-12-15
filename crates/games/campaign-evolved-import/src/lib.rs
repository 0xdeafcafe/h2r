//! Campaign Evolved geometry into playable store tags.
//! See docs/games/campaign-evolved/import.md.
#![forbid(unsafe_code)]

mod geometry;
pub mod automatic;
pub mod assets;
pub mod visual_build;
pub mod visual_source;
pub mod visual_assemble;
pub mod objects;
mod objects_projectiles;
mod scenario;
pub mod source;
pub mod source_sockets;
mod writer;

pub use geometry::{BspGeometry, LevelGeometry, MaterialGeometry, e10_stand_in};
pub use writer::{ImportReport, import_e10, import_e10_with_scenario};

use level_store::key::Game;
use tags::repo::TagFormat;

const GAME: Game = Game::new("campaign-evolved", "campaign-evolved\\", TagFormat::Halo2, "Campaign Evolved");

/// Store identity of a converted Campaign Evolved level.
pub const fn game() -> Game {
    GAME
}

/// Register the game's store namespace in an app that opens imported levels.
pub fn register() {
    Game::register(GAME);
}
