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

/// The Forge sheet screens by name (`forge_screens::Kind::screen`, in
/// `game`). Screen docs name them in `open:`, and a doc is checked when
/// it is parsed, which can be before Forge registers its screens (and is,
/// in this crate's tests), so the names live here as data. `game`'s
/// `forge_screens` tests hold the two lists equal.
pub const FORGE_SHEETS: &[&str] = &[
    "forge.objects",
    "forge.properties",
    "forge.coordinates",
    "forge.tools",
    "forge.settings",
    "forge.link",
    "forge.question",
    "forge.menu",
    "forge.controls",
    "forge.games",
    "forge.variants",
    "forge.variant",
    "forge.map-limits",
    "forge.waves",
    "forge.rounds",
    "forge.round",
    "forge.wave",
    "forge.squads",
    "forge.squad",
    "forge.wave-problems",
    "forge.enemy-types",
    OBJECT_ACTIONS,
];
