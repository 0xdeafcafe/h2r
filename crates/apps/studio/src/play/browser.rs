//! The browser build's `play`: the game that plays in the page, and what the
//! tag form says of an edit whether one does or not
//! (docs/apps/studio-web/web-play.md).

pub mod effect;
/// The game in the page.
#[path = "browser_game.rs"]
pub mod game;

/// What the level's light and air are set through.
pub mod engine {
    mod light;
    mod page;
    pub use light::{Lighting, sun_params};
    pub use page::Engine;
}
pub mod local;
pub mod page_sync;
mod placed;
pub(crate) mod sync;
mod tag_diff;
/// The scripts the game has of its own, by what a start would name them.
pub mod mode;
pub mod sun;

/// The marks a game's answers put on the form's rows: none come here.
pub mod issues {
    mod index;
    pub use index::{Issue, IssueIndex, Kind};
}

/// What the page's game is asked to do with a tag.
pub mod try_it {
    mod needs;
    mod page;
    pub use ::try_range::{Kind, Part};
    use needs::made_of;
    pub use needs::{fired_by, seats};
    pub use page::{Op, View, ended, follow, off, request, waits};
}

/// The words for when an edit shows in a game.
pub mod tag_sync {
    pub use super::effect::{Effect, LOADED_BSP_NOTE, effect, row};
}

/// What a game says of its lights: nothing comes here.
pub mod light_tools {
    #[derive(Debug, Default)]
    pub struct LightTools {
        pub inspect: crate::app::light_inspect::Inspector,
    }
}

/// What the native build keeps beside its game: here, the level's light, air
/// and water of its own.
#[derive(Debug, Default)]
pub struct Bridge {
    /// The game that is paired: none.
    pub published: Option<serde_json::Value>,
    pub light_tools: light_tools::LightTools,
    pub engine: engine::Engine,
    pub environment: crate::app::environment::EnvState,
    /// The game in the page, which speaks through the host and not by pairing.
    pub game: game::Game,
    pub game_picture: Option<game::Picture>,
    /// The World showed it, or would have, in the last frame.
    pub game_in_view: bool,
    /// The tag that is tried in it.
    pub trying: try_it::View,
    /// A trial whose start is still to be asked of the page.
    pub trial_due: Option<page_play::Trying>,
    /// What the game has of the level's edits.
    pub sync: page_sync::PageSync,
    /// The Changes pane asked for the game to start again.
    pub restart_due: bool,
}

impl Bridge {
    /// Whether a game is paired: the browser has none.
    pub fn has_game(&self) -> bool {
        self.published.is_some()
    }
}

pub use effect::LinkTone;
