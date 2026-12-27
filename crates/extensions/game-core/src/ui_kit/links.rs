//! A button of a screen, by a typed name, and the screen its file sends it
//! to ([`crate::ui_kit::data::links`], docs/extensions/game/ui-screens.md, "Links").
//!
//! Rust keeps the decisions: what a press does first, and which of the
//! conditions the file lists holds now. Where the button then goes is the
//! file's.
//!
//! ```ignore
//! pub const INVITE_LINK: Link = Link::new("coop", "invite");
//! ROW_INVITE => Chosen::Open(INVITE_LINK.to()),
//! ```

use std::sync::LazyLock;

use crate::ui_kit::data::links::{LinkDoc, SharedLinks, parse_shared, takes};
use crate::ui_kit::data::{docs, screen};

/// A button that opens a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    /// The screen it is on: one of ours, or a key of `links.yaml`.
    pub from: &'static str,
    /// Its id there.
    pub id: &'static str,
    /// The conditions Rust answers for it, as the file must list them.
    pub when: &'static [&'static str],
}

static SHARED: LazyLock<SharedLinks> =
    LazyLock::new(|| parse_shared(&docs::installed().links).unwrap_or_else(|e| panic!("{e}")));

/// The links of `links.yaml`.
pub fn shared() -> &'static SharedLinks {
    &SHARED
}

impl Link {
    pub const fn new(from: &'static str, id: &'static str) -> Link {
        Link { from, id, when: &[] }
    }

    pub const fn when(self, when: &'static [&'static str]) -> Link {
        Link { when, ..self }
    }

    /// What its file says of it.
    pub fn doc(&self) -> Option<LinkDoc> {
        match screen(self.from) {
            Some(doc) => doc.links.get(self.id).cloned(),
            None => shared().get(self.from)?.get(self.id).cloned(),
        }
    }

    /// The screen it opens.
    pub fn to(&self) -> &'static str {
        self.to_when(None)
    }

    /// The screen it opens while the condition `holds`. A file that does
    /// not name the button opens nothing, and the log says so: the empty
    /// name is no screen.
    pub fn to_when(&self, holds: Option<&str>) -> &'static str {
        debug_assert!(holds.is_none_or(|c| self.when.contains(&c)), "{self:?} has no condition {holds:?}");
        let to = self
            .doc()
            .ok_or_else(|| "its file has no such link".to_owned())
            .and_then(|d| takes(self.from, self.id, d.to(holds)));
        to.unwrap_or_else(|why| {
            logging::warn!(target: "ui", "links: {} of {} opens nothing: {why}", self.id, self.from);
            ""
        })
    }

    /// The loader of the screen it opens, once that screen's class is built.
    pub fn loader(&self) -> Option<u32> {
        crate::list_class::loader_of(self.to())
    }

    /// What is wrong between it and its file: no such button, or other
    /// conditions than Rust answers.
    pub fn wrong(&self) -> Option<String> {
        let Some(doc) = self.doc() else {
            return Some(format!("{} has no link {:?}", self.from, self.id));
        };
        let listed: Vec<&str> = doc.when.keys().map(String::as_str).collect();
        (listed != self.when).then(|| format!("{} {}: the file lists {listed:?}, Rust answers {:?}", self.from, self.id, self.when))
    }
}

/// The class a screen of ours is registered as, where it is not its name.
pub fn class_of(screen: &str) -> &str {
    match screen {
        "skulls.mp" => crate::skulls_mp_row::MP_SCREEN,
        s => s,
    }
}

/// The buttons this crate opens screens with. A feature crate has its own
/// list beside its screens.
pub const LINKS: [Link; 27] = [
    crate::campaign_menu::CAMPAIGN_LINK,
    crate::campaign_menu::LEVEL_LINK,
    crate::campaign_menu::home::NEW_LINK,
    crate::campaign_menu::home::COOP_LINK,
    crate::skulls_screen::DIFFICULTY_LINK,
    crate::skulls_menu::REVIEW_LINK,
    crate::skulls_menu::SANDBOX_LINK,
    crate::h1_options::REVIEW_LINK,
    crate::skulls_mp_row::SKULLS_LINK,
    crate::variant_page::MORE_LINK,
    crate::h1_options_row::SANDBOX_LINK,
    crate::clankers::SETUP_LINK,
    crate::firefight_options::SETUP_LINK,
    crate::variant_quick::page::SETUP_LINK,
    crate::map_select::CATEGORY_LINK,
    crate::mods_screen::MODS_LINK,
    crate::mods_screen::MAP_LINK,
    crate::mods_screen::PACK_LINK,
    crate::mods_screen::PACK_MAP_LINK,
    crate::coop_live::COOP_LINK,
    crate::coop_live::INVITE_LINK,
    crate::layout_glue::THEATER_LINK,
    crate::pause_change_map::setup::MAP_LINK,
    crate::pause_change_map::setup::TYPES_LINK,
    crate::pause_change_map::setup::QUICK_LINK,
    crate::pause_change_map::setup::CLANKERS_LINK,
    crate::pause_change_map::setup::TYPE_LINK,
];

/// Every link the files have, as `screen id`.
pub fn listed() -> Vec<String> {
    let ours = crate::ui_kit::data::names().into_iter().filter_map(screen);
    let mut all: Vec<String> =
        ours.flat_map(|d| d.links.keys().map(|id| format!("{} {id}", d.screen)).collect::<Vec<_>>()).collect();
    all.extend(shared().iter().flat_map(|(from, links)| links.keys().map(move |id| format!("{from} {id}"))));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where every button of this crate went while Rust named the screen.
    #[test]
    fn every_button_goes_to_the_screen_it_did() {
        let to: Vec<(String, &str)> = LINKS.iter().map(|l| (format!("{} {}", l.from, l.id), l.to())).collect();
        let want = [
            ("game:6 campaign", "campaign-home"),
            ("game:11 level", "campaign-rally"),
            ("campaign-home new", "campaigns"),
            ("campaign-home coop", "campaigns"),
            ("game:12 difficulty", "skulls"),
            ("skulls review", "skulls.start"),
            ("skulls sandbox", "skulls.sandbox"),
            ("skulls.sandbox review", "skulls.start"),
            ("game:178 skulls", "skulls.mp"),
            ("game:178 more", "variant-more-options"),
            ("game:23 sandbox", "h1-options"),
            ("game:23 clankers", "clankers"),
            ("game:23 firefight", "firefight"),
            ("game:23 quick", "variant-quick"),
            ("map-categories category", "map-list"),
            ("game:186 mods", "mods"),
            ("mods map", "mods.detail"),
            ("mods pack", "mods.pack"),
            ("mods.pack map", "mods.detail"),
            ("game:186 coop", "coop"),
            ("coop invite", "coop.friends"),
            ("game:6 theater", "theater.films"),
            ("pause-game-setup map", "pause-map-categories"),
            ("pause-game-setup types", "pause-game-types"),
            ("pause-game-setup quick", "pause-quick-options"),
            ("pause-game-setup clankers", "pause-clanker-options"),
            ("pause-game-types type", "pause-game-rules"),
        ];
        let want: Vec<(String, &str)> = want.map(|(from, to)| (from.to_owned(), to)).to_vec();
        assert_eq!(to, want);
        assert_eq!(crate::coop_live::COOP_LINK.to_when(Some(crate::coop_live::GUEST)), "coop.join");
    }

    #[test]
    fn rust_answers_the_conditions_the_files_list() {
        let bad: Vec<String> = LINKS.iter().filter_map(Link::wrong).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// The names a link may go to are those of the features' own screens.
    #[test]
    fn the_screens_a_link_can_open_are_ones_there_are() {
        use crate::ui_kit::data::links::{FORGE, MENUS, PAUSE};
        // Those Rust draws with no file.
        let drawn = ["video", "video.display", "video.graphics", "voice", "map-list", "live.join", "forge.coordinates"];
        for g in MENUS.iter().chain(&PAUSE).chain(&FORGE) {
            let there = screen(g.name).is_some() || drawn.contains(&g.name) || g.name.starts_with("pause-");
            assert!(there, "{}", g.name);
        }
        assert_eq!(class_of("skulls.mp"), "skulls-mp");
        assert_eq!(class_of("mods"), "mods");
    }
}
