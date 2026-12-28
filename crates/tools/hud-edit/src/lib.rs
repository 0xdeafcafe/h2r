//! The HUD editor's logic, with no UI toolkit (docs/tools/hud-edit/hud-editor.md):
//!
//! - [`layout`]: the `nhdt` widget bytes the engine reads, and the field
//!   table the property panel is drawn from;
//! - [`place`]: where the engine puts a widget, each rule with its proof;
//! - [`state`]: the game state a HUD is previewed at, the widgets' inputs
//!   and the engine's state gate;
//! - [`model`]: a map's HUDs and who names them, one HUD's widgets;
//! - [`render`]: the 640 by 480 preview from the map's bitmaps and the
//!   disc's fonts;
//! - [`overlay`]: the same walk as ordered overlay items, what the native
//!   renderer's overlay stage draws;
//! - [`shapes`]: the preview in every shape of the window and of the split
//!   screen, side by side;
//! - [`checks`]: overlaps, art off the screen, text spilling out of its art;
//! - [`session`]: edits, undo and redo, the patched-map save.
//!
//! Nothing here holds game data: maps come from the user's own disc.

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod checks;
mod effects;
#[cfg(feature = "fixture")]
pub mod fixture;
pub mod layout;
mod material;
pub mod model;
pub mod overlay;
pub mod place;
pub mod render;
pub mod session;
pub mod shapes;
pub mod state;

pub use layout::Mode;
pub use model::{Hud, HudEntry, Value, Widget, WidgetKey, WidgetKind};
pub use session::HudSession;
pub use state::HudState;

#[cfg(test)]
mod tests;
