//! The game's screens about one level, drawn from the disc the other
//! screens are drawn from (`ui_kit::preview::level_preview`,
//! docs/apps/studio/design/level-picture.md, "In the game").

use crate::app::screen_kit::ui_kit::preview::level_preview::{Kind, Level, Screen, Shape};
use crate::app::screen_kit::ui_kit::preview::{Canvas, Image};

use super::UiScreens;

impl UiScreens {
    /// `screen` with `level` on it, in a window of `shape`. Without a disc,
    /// what to open.
    #[cfg(feature = "native")]
    pub(crate) fn level_screen(
        &mut self,
        level: &Level,
        screen: Screen,
        shape: Shape,
    ) -> Result<Canvas, String> {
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
    #[cfg(feature = "native")]
    pub(crate) fn level_names(&mut self, kind: Kind) -> Vec<(String, String)> {
        self.disc().map(|d| d.levels(kind)).unwrap_or_default()
    }

    /// A picture of the disc's lists, for the border every slot has.
    #[cfg(feature = "native")]
    pub(crate) fn level_slot(&mut self) -> Option<Image> {
        self.disc()?.level_slot(None)
    }

    /// The page draws the two flat screens over the disc's ranges.
    #[cfg(not(feature = "native"))]
    pub(crate) fn level_screens(
        &mut self,
        mut level: Level,
        stem: Option<&str>,
        shape: Shape,
    ) -> Result<Vec<Canvas>, String> {
        use crate::app::art_reads::READING;

        if self.disc().is_none() {
            return Err(self.disc_error().map(str::to_owned).unwrap_or_else(|| {
                if self.has_files() {
                    READING.to_owned()
                } else {
                    "Open the Halo 2 disc to see its menus".to_owned()
                }
            }));
        }
        self.drawn(("the level's menu previews", 0), |screens| {
            let disc = screens.disc().expect("opened the main menu");
            if let Some(stem) = stem {
                let names = disc.levels(level.kind);
                level.row = names
                    .iter()
                    .position(|(map, _)| map.eq_ignore_ascii_case(stem))
                    .unwrap_or(0);
                level.rows = names.into_iter().map(|(_, name)| name).collect();
                if let Some(row) = level.rows.get_mut(level.row) {
                    row.clone_from(&level.name);
                }
            }
            Screen::ALL
                .into_iter()
                .map(|screen| disc.render_level(&level, screen, shape))
                .collect()
        })
        .ok_or_else(|| READING.to_owned())?
        .map_err(|why| format!("{why:#}"))
    }
}
