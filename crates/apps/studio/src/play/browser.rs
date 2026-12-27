//! The browser build's `play`: no game runs beside the page, so what is
//! here is what the tag form says of an edit whether one does or not
//! (docs/apps/studio-web/viewport-desk.md, "The shell").

pub mod effect;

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

pub use effect::LinkTone;
