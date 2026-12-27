//! The game's screens about one level, drawn from the disc the other
//! screens are drawn from (`ui_kit::preview::level_preview`,
//! docs/apps/studio/design/level-picture.md, "In the game").

use crate::app::screen_kit::ui_kit::preview::level_preview::{Kind, Level, Screen, Shape};
use crate::app::screen_kit::ui_kit::preview::{Canvas, Image};

use super::UiScreens;

impl UiScreens {
    /// `screen` with `level` on it, in a window of `shape`. Without a disc,
    /// what to open.
    pub(crate) fn level_screen(&mut self, level: &Level, screen: Screen, shape: Shape) -> Result<Canvas, String> {
        match self.disc() {
            Some(disc) => disc.render_level(level, screen, shape).map_err(|e| format!("{e:#}")),
            None => Err(match self.disc_error() {
                Some(why) => format!("The game's screens did not open: {why}"),
                None => "The game's screens come from your Halo 2 disc. Open it to see the level on them".to_owned(),
            }),
        }
    }

    /// The disc's levels of `kind`, each one's map file and its name, in the
    /// order the game lists them.
    pub(crate) fn level_names(&mut self, kind: Kind) -> Vec<(String, String)> {
        self.disc().map(|d| d.levels(kind)).unwrap_or_default()
    }

    /// A picture of the disc's lists, for the border every slot has.
    pub(crate) fn level_slot(&mut self) -> Option<Image> {
        self.disc()?.level_slot(None)
    }
}
