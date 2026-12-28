//! What Home, Getting started and the guide show of the guide's pages
//! (`app::guide`): their icons, the steps somebody takes first, and what is
//! new.

use super::kit::icon::Icon;
use crate::app::App;
use crate::app::guide;

/// Every change made, on the web.
#[cfg(feature = "native")]
pub(super) const CHANGES: &str = "https://github.com/0xdeafcafe/h2r/commits/master";

/// Page `id`'s icon in the list, and that of what it is about.
pub(super) fn icon(id: &str) -> Icon {
    match guide::topic_of(id).map_or(id, |t| t.editor) {
        _ if id == "make-colour" => Icon::Paint,
        guide::START => Icon::Star,
        guide::KEYS => Icon::Key,
        "level" => Icon::Level,
        "geometry" => Icon::Mesh,
        "ground" => Icon::Ground,
        "water" => Icon::Water,
        "building" => Icon::Building,
        "sky" => Icon::Sky,
        "people" => Icon::Squad,
        "asset" => Icon::New,
        "model" => Icon::Vehicle,
        "rig" => Icon::Bone,
        "mocap" => Icon::Walk,
        "material" => Icon::Material,
        "effect" => Icon::Effect,
        "picture" => Icon::Picture,
        "sound" => Icon::Sound,
        "voice" => Icon::Mic,
        "cinematic" => Icon::Film,
        "short-film" => Icon::Clip,
        "captures" => Icon::Camera,
        "hud" => Icon::Controller,
        "words" => Icon::Text,
        "headset" => Icon::Headset,
        "game-types" => Icon::Rules,
        "scripts" => Icon::Script,
        "tags" => Icon::Label,
        "values" => Icon::Graph,
        "packages" => Icon::Package,
        "history" => Icon::Clock,
        "games" => Icon::Disc,
        "playing" => Icon::Play,
        "checks" => Icon::Done,
        "devices" => Icon::Device,
        "original-xbox" => Icon::Save,
        "assistant" => Icon::Chat,
        "spark" => Icon::Bot,
        "settings" => Icon::Settings,
        _ => Icon::Help,
    }
}

/// Show `page` of the guide (`App::open_guide`).
pub(super) fn show(app: &mut App, page: &str) {
    if let Err(why) = app.open_guide(page) {
        app.error(why);
    }
}

/// Getting started with `topic` picked.
pub(super) fn show_topic(app: &mut App, topic: &guide::Topic) {
    show(app, &format!("{}/{}", guide::START, topic.id));
}

/// What somebody does first, in order: its name, what is said of it on a
/// first run, and what pressing it does.
#[derive(Clone, Copy, Debug)]
pub(super) struct Step {
    pub name: &'static str,
    pub about: &'static str,
    pub does: &'static str,
}

pub(super) const STEPS: [Step; 4] = [
    Step { name: "Add your disc", about: "", does: "Asks where your Halo 2 disc is. ick reads it where it is and never changes it" },
    Step { name: "Open a level", about: "Beaver Creek is a good first one: small, with a bit of everything.", does: "Lists every level of your disc" },
    Step {
        name: "Change something",
        about: "Drag a rock, or the sun. It is kept in a package of your own.",
        does: "Goes to the level, where anything can be picked and dragged",
    },
    Step {
        name: "Play it",
        about: "ick makes the game in the background from the moment your disc is in. The first time takes a few minutes, and you can work while it does.",
        does: "Goes to the level. Play is in the bar over it",
    },
];

/// Where something new is seen.
#[cfg(feature = "native")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seen {
    /// The command that opens it.
    Shown(&'static str),
    /// It needs something open first: its page of the guide.
    Read(&'static str),
}

/// One thing this version has that the last had not.
#[cfg(feature = "native")]
#[derive(Clone, Copy, Debug)]
pub(super) struct News {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub at: Seen,
}

#[cfg(feature = "native")]
pub(super) const NEWS: [News; 5] = [
    News { id: "tracks", name: "Sounds on tracks", about: "Cut, fade and mix, and hear it where it is in the level.", at: Seen::Shown("new-sound") },
    News { id: "pictures", name: "Pictures, painted here", about: "Paint in layers, or bring one in, and see it on the thing it is for.", at: Seen::Shown("new-asset") },
    News { id: "menus", name: "Every menu as a picture", about: "The game's own menus, as the game draws them. Pick a move to change it.", at: Seen::Shown("engine-ui") },
    News { id: "game-types", name: "Game types in one list", about: "Each with what it changes, its presets and its script.", at: Seen::Shown("game-content") },
    News { id: "mouths", name: "Mouths that follow words", about: "From the line, or shaped by hand.", at: Seen::Read("voice") },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// No two pages of one folder look alike in the list.
    #[test]
    fn every_page_has_its_own_icon() {
        for shelf in [guide::Shelf::Make, guide::Shelf::Editors, guide::Shelf::Keeping] {
            let icons: Vec<Icon> = guide::pages(shelf).into_iter().map(icon).collect();
            for (n, icon) in icons.iter().enumerate() {
                assert!(*icon != Icon::Help && !icons[n + 1..].contains(icon), "{shelf:?} {icon:?}");
            }
        }
    }

    #[cfg(feature = "native")]
    #[test]
    fn what_is_new_opens_something_there_is() {
        for news in NEWS {
            match news.at {
                Seen::Shown(id) => assert!(crate::app::commands::catalogue::find(id).is_some(), "{id}"),
                Seen::Read(page) => assert!(guide::known(page).is_some(), "{page}"),
            }
        }
    }
}
