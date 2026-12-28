//! The UI kit: screens of ours over [`crate::list_class`], declared rather
//! than hand-wired, so the mistakes earlier screens made cannot be made
//! again (docs/extensions/game/ui-screens.md).
//!
//! - [`animation`]: tick-driven page transitions for the UI builder.
//! - [`card`]: cards, the card row and the carousel, from a doc's `cards:`
//!   block; [`card_screen`] is their class in the game.
//! - [`choice`]: a row of many choices over a setting ([`choice::ChoiceRow`]).
//! - [`dialog`]: modal dialogs over the screen beneath ([`dialog::DialogSpec`]).
//! - [`dialog_tag`]: a dialog's tag pieces and tag copy, and the request
//!   that opens it as the game opens its dialogs.
//! - [`floating`]: the floating menu over the 3D view, from a doc's
//!   `floating:` block.
//! - [`game_links`]: buttons of the game's own menus that a package sends to
//!   another screen.
//! - [`ids`]: the one registry of string-id families, checked at compile
//!   time.
//! - [`inject`]: our screens as real `wgit` tags in the maps
//!   (docs/extensions/game/ui-in-maps.md).
//! - [`retail_edits`]: retail screens' tag edits as data, applied to the
//!   maps with our screens.
//! - [`input`]: events as inputs, named glyphs and legends, the opener's
//!   press guard.
//! - [`lifecycle`]: close as B does, and work that waits for the free.
//! - [`spec`]: a screen as data ([`spec::Describe`]) and the static checks.
//! - [`screen`]: a declared screen ([`screen::KitScreen`]) on the list
//!   class.
//! - [`settings`]: the shared settings dialog, built from its doc.
//! - [`skin`]: list skins of ours as data, built by the package's `skin` item.
//! - [`screens`]: our existing screens described, with samples.
//! - [`preview`]: a screen drawn offline from the disc's tags and fonts.
//! - [`picker`]: the value picker, retail's `low_level_settings`.
//! - [`points`]: the data points features register by name.
//! - [`page`]: a screen's behaviour as a pure state machine, table-tested.
//! - [`data`]: our screens' presentation, in `assets/ui/` (YAML).
//! - [`components`]: the design system, its specimens and the layout
//!   gallery.
//! - [`consistency`]: where screens drift from the design system.
//! - [`findings`]: every check's findings for one screen state.
//! - [`views`]: whole arrangements by name, with checked options, placed on
//!   the design file's grid (docs/extensions/game/ui-views.md).
//! - [`icons`]: every icon a menu can use, by name.

pub mod animation;
pub mod card;
pub mod card_screen;
pub mod choice;
pub mod components;
pub mod consistency;
pub mod content;
pub mod data;
pub mod dialog;
pub mod dialog_tag;
pub mod findings;
pub mod floating;
pub mod forge_body;
pub mod game_links;
pub mod icons;
pub mod ids;
pub mod inject;
pub mod input;
pub mod layout;
pub mod level_art;
pub mod lifecycle;
pub mod links;
pub mod main_menu;
pub mod page;
pub mod parts;
pub mod picker;
pub mod points;
pub mod preview;
pub mod screen_ids;
pub mod retail_edits;
pub mod screen;
pub mod screen_registry;
pub mod screens;
pub mod settings;
pub mod skin;
pub mod spec;
pub mod text;
pub mod text_fit;
pub mod view;
pub mod views;
