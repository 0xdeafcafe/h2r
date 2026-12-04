//! The names of screens the kit's checks and previews know that leaf
//! features own (Theater's pages, the Forge object actions menu), so the
//! kit names them without depending on the feature. The feature's own module
//! re-exports its names from here, and registers the screens' pages with
//! [`crate::ui_kit::screens::register`].

/// Theater's film list.
pub const FILMS: &str = "theater.films";
/// One film's page.
pub const DETAIL: &str = "theater.film";
/// The playback panel.
pub const OVERLAY: &str = "theater.playback";
/// Theater's loading page.
pub const LOADING: &str = "theater.loading";
/// The pause menu Theater adds over a film.
pub const PAUSE_MENU: &str = "theater.pause-menu";
/// The main menu's Theater row text.
pub const THEATER_MENU_LABEL: &str = "THEATER";
/// The Forge object actions menu's screen (`forge_screens::sheet::Kind::ObjectActions`).
pub const OBJECT_ACTIONS: &str = "forge.object-actions";
