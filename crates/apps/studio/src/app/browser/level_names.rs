//! What a level is called in the browser, and the levels there are to open:
//! the native build's names and order (`app/level_names.rs`,
//! `app/level_catalog.rs`), from the lists of the disc's main menu
//! (docs/apps/studio-web/web-editor.md, "What a level is called").

use super::App;
use super::map_cards::shared_map_name;
use crate::web::start::Listed;

impl App {
    /// The level of the map file `map`, by the name its game has for it. One
    /// that no list names keeps its file's.
    pub(crate) fn name_of_map(&self, map: &str) -> String {
        let bare = map.strip_suffix(".map").unwrap_or(map);
        if let Some(name) = shared_map_name(bare) {
            return name.to_owned();
        }
        if let Some(name) = self.start.others.title(bare) {
            return name;
        }
        if let Some((name, _)) = self.level_cards.listed(bare) {
            return name.to_owned();
        }
        // One somebody made has the name they gave it, not its file's.
        let made = self.made_maps.list().iter().find(|m| m.name.eq_ignore_ascii_case(bare));
        made.map_or_else(|| map.to_owned(), |m| m.title.clone())
    }

    /// What the game's lists say of the open level.
    pub(crate) fn level_says(&self) -> Option<String> {
        let (_, says) = self.level_cards.listed(self.loaded_map()?)?;
        (!says.is_empty()).then(|| says.to_owned())
    }

    /// Every map that opens, for the Open dialog.
    pub(crate) fn listed_maps(&self) -> Vec<Listed> {
        self.start.listed(|map| self.name_of_map(map))
    }

    /// The levels that open, for Home and Games.
    pub(crate) fn listed_levels(&self) -> Vec<Listed> {
        self.start.levels(|map| self.name_of_map(map))
    }
}
