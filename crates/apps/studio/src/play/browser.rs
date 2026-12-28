//! The browser build's `play`: no game runs beside the page, so what is
//! here is what the tag form says of an edit whether one does or not
//! (docs/apps/studio-web/viewport-desk.md, "The shell").

pub mod effect;

/// What the level's light and air are set through.
pub mod engine {
    mod light;
    mod page;
    pub use light::{Lighting, sun_params};
    pub use page::Engine;
}
pub mod local;
/// The scripts the game has of its own, by what a start would name them.
pub mod mode;
pub mod sun;

/// The marks a game's answers put on the form's rows: none come here.
pub mod issues {
    mod index;
    pub use index::{Issue, IssueIndex, Kind};
}

/// What the running game would be asked to do with a tag.
pub mod try_it {
    mod kind;
    pub use kind::Kind;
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
}

impl Bridge {
    /// Whether a game is paired: the browser has none.
    pub fn has_game(&self) -> bool {
        self.published.is_some()
    }
}

pub use effect::LinkTone;
