//! What the command pane shows for no words at all, after what was used
//! last: the commands a person is likeliest to want on the page in front
//! (docs/apps/studio/command-pane.md). Written out by hand, best first.

use crate::app::Doc;
use crate::app::shell::{LinkPage, Page};

/// Ids of the command table for `page`, the most useful first.
pub(super) fn on(page: Page) -> &'static [&'static str] {
    match page {
        Page::World | Page::Doc(Doc::Map) => &[
            "play", "place-tool", "ground-tool", "block-out", "light-tool", "save", "lightmaps", "check", "share-map", "scripts",
        ],
        Page::Scripts => &["save", "play", "new-code", "cinematics", "check"],
        Page::Cinematics => &["new-cinematic", "save", "play", "cinematic-drafts", "films", "scripts"],
        Page::Sky => &["sky-tool", "fog-tool", "light-tool", "save", "lightmaps", "play"],
        Page::Tag | Page::Doc(Doc::Tag(_) | Doc::SourceAsset(_)) => &["save", "preview-in-game", "only-here", "new-like", "extract", "tags"],
        Page::Doc(Doc::Asset(_)) => &["save", "preview-in-game", "new-asset", "extract", "tags"],
        Page::Doc(Doc::Material(_)) => &["save", "preview-in-game", "new-material", "new-asset", "tags"],
        Page::Doc(Doc::Sound(_) | Doc::Voice) => &["save", "preview-in-game", "new-sound", "new-sound-file", "game-audio"],
        Page::Doc(Doc::Package) => &["save", "new-asset", "open-package", "check", "share-map", "history"],
        Page::Doc(Doc::Rules) => &["save", "play", "rules-script", "game-content", "play-setup"],
        Page::Doc(Doc::Playlists | Doc::Skulls | Doc::Campaigns | Doc::GameContent) => {
            &["save", "play-setup", "game-content", "skulls", "campaigns", "play"]
        }
        Page::Doc(Doc::Forge) => &["save", "forge", "play", "share-map"],
        Page::Doc(Doc::Ui | Doc::Hud) => &["save", "preview-in-game", "text", "fonts", "controls", "export-hud"],
        Page::Link(LinkPage::Home | LinkPage::GettingReady | LinkPage::Games) => {
            &["maps", "new-map", "new-asset", "open-package", "open-source", "games", "guide", "settings"]
        }
        Page::Link(LinkPage::Session | LinkPage::Rendering | LinkPage::Objects | LinkPage::Profiler | LinkPage::Vr | LinkPage::Devices) => {
            &["play", "pause", "resume", "stop", "take-picture", "profiler", "engine-session", "device-builds"]
        }
        Page::Link(LinkPage::Pose | LinkPage::Films) => &["new-cinematic", "take-picture", "pose", "films", "cinematic-drafts", "save"],
        Page::Link(LinkPage::Strings | LinkPage::Fonts | LinkPage::Controls) => &["save", "text", "fonts", "controls", "preview-in-game"],
        Page::Link(LinkPage::Make | LinkPage::NewPicture) => &["new-asset", "new-material", "new-sound", "new-model-file", "new-effect", "save"],
        Page::Link(_) => &["maps", "new-asset", "save", "play", "check", "assistant", "guide", "settings"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    /// Every id is a row of the pane, once, whatever the page.
    #[test]
    fn a_page_lists_commands_the_pane_has() {
        let rows = super::super::menu_bar::entries(&App::new());
        let links = [
            LinkPage::Home, LinkPage::Session, LinkPage::Films, LinkPage::Fonts, LinkPage::Make, LinkPage::Settings,
        ];
        let docs = [Doc::Map, Doc::Voice, Doc::Package, Doc::Rules, Doc::Skulls, Doc::Forge, Doc::Hud, Doc::Asset(1), Doc::Material(1), Doc::Sound(1), Doc::SourceAsset(0)];
        let pages = [Page::World, Page::Scripts, Page::Cinematics, Page::Sky, Page::Tag].into_iter()
            .chain(links.map(Page::Link)).chain(docs.map(Page::Doc));
        for page in pages {
            let ids = on(page);
            for (n, id) in ids.iter().enumerate() {
                assert!(rows.iter().any(|row| row.id == format!("menu:{id}")), "{page:?}: {id}");
                assert!(!ids[..n].contains(id), "{page:?}: {id} twice");
            }
        }
    }
}
