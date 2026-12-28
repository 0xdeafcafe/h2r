//! The screens a level shows over the game: the pause menus, the in-game
//! settings and the notices (docs/apps/studio/main-menu.md, "In-game
//! screens").
//!
//! `mainmenu.map` lacks them. Every level holds its own copy, and
//! `shared.map` holds one of each. The tool reads the open level's, which
//! is the copy an edit changes, and `shared.map`'s with no level open.

use crate::app::screen_kit::ui_kit::preview::{Disc, MENU_MAP};

use super::{Pick, UiScreens};
use crate::App;
use crate::app::art_reads::is_reading;

/// The map read with no level open.
pub const SHARED_MAP: &str = "shared";

/// Maps of the disc that are no level.
const NOT_LEVELS: [&str; 3] = [MENU_MAP, SHARED_MAP, "single_player_shared"];

/// The in-game screens' map.
#[derive(Default)]
pub(super) struct InGame {
    /// The open level (none: [`SHARED_MAP`]).
    level: Option<String>,
    /// Its UI tags, opened when first asked for, or why not.
    disc: Option<Result<Disc, String>>,
}

impl InGame {
    fn map(&self) -> &str {
        self.level.as_deref().unwrap_or(SHARED_MAP)
    }

    /// Lets go of the disc read.
    pub(super) fn new_disc(&mut self) {
        self.disc = None;
    }
}

impl UiScreens {
    /// The map the in-game screens are read from.
    pub fn ingame_map(&self) -> &str {
        self.ingame.map()
    }

    /// Why the in-game screens did not read.
    pub fn ingame_error(&self) -> Option<&str> {
        self.ingame.disc.as_ref()?.as_ref().err().map(String::as_str)
    }

    fn ingame_disc(&mut self) -> Option<&Disc> {
        if self.ingame.disc.is_none() {
            let files = self.files.clone()?;
            let map = self.ingame.map();
            let read = files.read(("the in-game map", 0), || files.open(map)).map_err(|why| format!("{map}.map: {why}"));
            // Its bytes may be on their way: what was read then is not the disc's.
            if !files.lacks() && !read.as_ref().is_err_and(|why| is_reading(why)) {
                self.ingame.disc = Some(read);
            }
        }
        self.ingame.disc.as_ref()?.as_ref().ok()
    }

    /// Whether the bytes its map opens from are on their way.
    pub(super) fn ingame_reading(&self) -> bool {
        self.files.is_some() && self.ingame.disc.is_none()
    }

    /// Whether `tag` is a screen `mainmenu.map` lacks and the in-game map
    /// has.
    pub fn is_ingame(&mut self, tag: &str) -> bool {
        self.disc().is_some_and(|d| !d.has_screen(tag)) && self.ingame_disc().is_some_and(|d| d.has_screen(tag))
    }

    /// The map retail screen `tag` is read from and edited in.
    pub fn map_of(&mut self, tag: &str) -> String {
        if self.is_ingame(tag) { self.ingame.map().to_owned() } else { MENU_MAP.to_owned() }
    }

    /// The disc's tags retail screen `tag` is drawn from.
    pub(crate) fn disc_of(&mut self, tag: &str) -> Option<&Disc> {
        if self.is_ingame(tag) { self.ingame_disc() } else { self.disc() }
    }

    /// The disc's tags the screen shown is drawn from.
    pub(super) fn shown_disc(&mut self) -> Option<&Disc> {
        match self.pick.clone() {
            Some(Pick::Retail { tag, .. }) => self.disc_of(&tag),
            _ => self.disc(),
        }
    }

    /// The screens only the in-game map has.
    pub(super) fn ingame_screens(&mut self) -> Vec<String> {
        let all = self.ingame_disc().map(Disc::retail_screens).unwrap_or_default();
        let Some(menu) = self.disc() else { return Vec::new() };
        all.into_iter().filter(|t| !menu.has_screen(t)).collect()
    }

    /// Reads the in-game screens from `level` (none: [`SHARED_MAP`]) from
    /// now on; true when that is another map. What was read of the last
    /// one goes: its edits are its own tag document's.
    fn set_level(&mut self, level: Option<&str>) -> bool {
        let same = match (&self.ingame.level, level) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return false;
        }
        if matches!(self.ingame.disc, Some(Ok(_))) {
            for tag in self.ingame_screens() {
                self.edit.forget_retail(&tag);
            }
        }
        self.ingame = InGame { level: level.map(str::to_owned), disc: None };
        self.menu = None;
        self.gallery.new_disc();
        self.redraw();
        true
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The in-game screens come from the open level when the disc has it.
    /// A name to compare, so the tool calls it every frame.
    pub fn sync_ui_level(&mut self) {
        let level = self.loaded_map().filter(|m| !NOT_LEVELS.iter().any(|n| n.eq_ignore_ascii_case(m)));
        // The browser's open map is always one of its disc's.
        #[cfg(feature = "native")]
        let level = level.filter(|m| self.maps().iter().any(|have| have.eq_ignore_ascii_case(m)));
        let level = level.map(str::to_owned);
        if self.ui_screens.set_level(level.as_deref())
            && let Some(Pick::Retail { tag, .. }) = self.ui_screens.pick.clone()
        {
            self.ui_retail_picked(&tag);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no disc every retail screen is the menu's, and the in-game
    /// map follows the level named.
    #[test]
    fn the_ingame_map_is_the_open_level_or_shared() {
        let mut s = UiScreens::default();
        assert_eq!(s.ingame_map(), SHARED_MAP);
        assert!(!s.set_level(None));
        assert!(s.set_level(Some("coagulation")));
        assert!(!s.set_level(Some("Coagulation")), "map names have no case");
        assert_eq!(s.ingame_map(), "coagulation");
        assert_eq!(s.map_of(r"ui\screens\multiplayer\mp_menu\mp_menu"), MENU_MAP, "no disc says otherwise");
        assert!(s.set_level(None));
        assert_eq!(s.ingame_map(), SHARED_MAP);
    }

    /// On the owner's disc: `shared.map`'s pause menus and Coagulation's
    /// own, listed once each and drawn. The pictures go to `H2_SHOTS` when
    /// it is set.
    #[test]
    #[ignore = "needs the owner's disc image (H2_DISC)"]
    fn disc_the_ingame_screens_draw_from_shared_and_a_level() {
        let iso = std::env::var_os("H2_DISC")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
        let mut s = UiScreens::default();
        s.set_disc(Some(&iso));
        for (level, screens) in [(None, 9), (Some("coagulation"), 8), (Some("05a_deltaapproach"), 6)] {
            s.set_level(level);
            let map = s.ingame_map().to_owned();
            let own = s.ingame_screens();
            assert_eq!(s.ingame_error(), None);
            assert_eq!(own.len(), screens, "{map}: {own:?}");
            let listed = s.retail();
            for tag in own {
                assert_eq!(listed.iter().filter(|t| **t == tag).count(), 1, "{tag}");
                assert_eq!(s.map_of(&tag), map);
                s.select(Pick::retail(&tag)).unwrap();
                assert!(s.shot().is_some(), "{map} {tag}: {:?}", s.last);
                if let Some(dir) = std::env::var_os("H2_SHOTS") {
                    let stem = tag.rsplit('\\').next().unwrap();
                    s.shot().unwrap().canvas.write_png(&std::path::Path::new(&dir).join(format!("ingame-{map}-{stem}.png"))).unwrap();
                }
            }
        }
        assert_eq!(s.map_of(super::super::menu::MAIN_MENU_TAG), MENU_MAP);
    }
}
