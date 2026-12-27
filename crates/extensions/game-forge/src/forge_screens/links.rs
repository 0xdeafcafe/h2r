//! Forge's buttons that open a page of its own, by the names their files
//! give them ([`crate::ui_kit::links`]). A row that opens the round, the
//! squad or the variant it stands for is no link: its page is that thing's.

use super::sheet::{Act, Kind};
use super::waves::Page;
use crate::ui_kit::links::Link;

/// The monitor's buttons (`content/ui/links.yaml`).
pub const MENU: Link = Link::new("place:forge", "menu");
pub const TOOLS: Link = Link::new("place:forge", "tools");
pub const TOOL_SETTINGS: Link = Link::new("place:forge", "settings");

/// The Forge menu's rows.
pub const SETTINGS: Link = Link::new("forge.menu", "settings");
pub const CONTROLS: Link = Link::new("forge.menu", "controls");
pub const VARIANTS: Link = Link::new("forge.menu", "variants");
pub const WAVES: Link = Link::new("forge.menu", "waves");
pub const ENEMY_TYPES: Link = Link::new("forge.menu", "enemy-types");

/// The rows of the Waves pages.
pub const ROUNDS: Link = Link::new("forge.waves", "rounds");
pub const PROBLEMS: Link = Link::new("forge.waves", "problems");
pub const COORDINATES: Link = Link::new("forge.wave", "coordinates");

pub const ALL: [Link; 11] = [
    MENU,
    TOOLS,
    TOOL_SETTINGS,
    SETTINGS,
    CONTROLS,
    VARIANTS,
    WAVES,
    ENEMY_TYPES,
    ROUNDS,
    PROBLEMS,
    COORDINATES,
];

/// What A does on the row of `link`: opens the page its file names.
pub fn act(link: Link) -> Act {
    match Kind::of_screen(link.to()) {
        Some(Kind::Rounds) => Act::Waves(Page::Rounds),
        Some(Kind::WaveProblems) => Act::Waves(Page::Problems),
        Some(kind) => Act::Open(kind),
        // The log has said why.
        None => Act::Info,
    }
}

/// The page a button of the monitor opens.
pub fn page(link: Link) -> Result<Kind, String> {
    Kind::of_screen(link.to()).ok_or_else(|| format!("{} opens no page of Forge.", link.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_opens_the_page_it_did() {
        let to = ALL.map(|l| l.to());
        let want = [
            "forge.menu",
            "forge.tools",
            "forge.settings",
            "forge.settings",
            "forge.controls",
            "forge.variants",
            "forge.waves",
            "forge.enemy-types",
            "forge.rounds",
            "forge.wave-problems",
            "forge.coordinates",
        ];
        assert_eq!(to, want);
        assert_eq!(act(WAVES), Act::Open(Kind::Waves));
        assert_eq!(act(ROUNDS), Act::Waves(Page::Rounds));
        assert_eq!(act(PROBLEMS), Act::Waves(Page::Problems));
        assert_eq!(page(MENU), Ok(Kind::Menu));
        let bad: Vec<String> = ALL.iter().filter_map(Link::wrong).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
