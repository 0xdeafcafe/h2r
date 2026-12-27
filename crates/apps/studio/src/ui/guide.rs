//! What ick can make, the steps somebody takes first, and what is new: the
//! words Home, Getting started and the guide share, and where each is read.
//! The guide's pages are the project's own (docs/apps/studio/guide), read on
//! the web.

use dear_imgui_rs::Ui;

use super::kit::button::open_web;
use super::kit::icon::Icon;

/// Where the guide is, and every change made.
macro_rules! repo {
    ($path:literal) => {
        concat!("https://github.com/0xdeafcafe/h2r/", $path)
    };
}

pub(super) const GUIDE: &str = repo!("blob/master/docs/apps/studio/guide/editor-guide.md");
pub(super) const CHANGES: &str = repo!("commits/master");
const MAPS: &str = repo!("blob/master/docs/apps/studio/guide/editor-guide-maps.md");
const CONTENT: &str = repo!("blob/master/docs/apps/studio/guide/editor-guide-content.md");
const EDITORS: &str = repo!("blob/master/docs/apps/studio/guide/editors.md");
const TYPES: &str = repo!("blob/master/docs/apps/studio/guide/editor-guide-variants.md");

/// Something that can be made.
#[derive(Clone, Copy, Debug)]
pub(super) struct Topic {
    pub id: &'static str,
    pub name: &'static str,
    /// What there is to it, in a few words.
    pub about: &'static str,
    /// What somebody has when they are done.
    pub have: &'static str,
    pub icon: Icon,
    /// The level whose picture shows it, from the disc there is; "" for one
    /// that no level shows.
    pub level: &'static str,
    pub page: &'static str,
}

pub(super) const TOPICS: [Topic; 10] = [
    Topic {
        id: "level",
        name: "A level",
        about: "Ground, bases, starts",
        have: "A level of your own that can be played: ground, a base, weapons and starts",
        icon: Icon::Level,
        level: "coagulation",
        page: MAPS,
    },
    Topic {
        id: "building",
        name: "A building",
        about: "Rooms that fit",
        have: "A building with rooms and stairs that fit each other, inside and out",
        icon: Icon::Building,
        level: "zanzibar",
        page: MAPS,
    },
    Topic {
        id: "sky",
        name: "Sky and fog",
        about: "Hours, moon, mist",
        have: "A level at another hour, with its moon, its clouds and its mist",
        icon: Icon::Sky,
        level: "beavercreek",
        page: MAPS,
    },
    Topic {
        id: "model",
        name: "A model or a vehicle",
        about: "Shape, damage, drive",
        have: "A Warthog that looks, breaks and drives as you like",
        icon: Icon::Vehicle,
        level: "",
        page: CONTENT,
    },
    Topic {
        id: "colour",
        name: "Colours and textures",
        about: "Recolour, or paint",
        have: "A thing of the game in colours of your own",
        icon: Icon::Paint,
        level: "",
        page: CONTENT,
    },
    Topic {
        id: "sound",
        name: "A sound",
        about: "Cut, mix, hear it",
        have: "A door of the game with a sound you cut and mixed",
        icon: Icon::Sound,
        level: "",
        page: CONTENT,
    },
    Topic {
        id: "voice",
        name: "A voice line",
        about: "A line and its mouth",
        have: "A new line for somebody, and their mouth to go with it",
        icon: Icon::Mic,
        level: "",
        page: CONTENT,
    },
    Topic {
        id: "cinematic",
        name: "A cinematic",
        about: "Shots, people, words",
        have: "A short scene: shots, people, words and music on one timeline",
        icon: Icon::Film,
        level: "ascension",
        page: EDITORS,
    },
    Topic {
        id: "hud",
        name: "A HUD",
        about: "Over the game, menus",
        have: "What is drawn over the game, moved and drawn your way",
        icon: Icon::Headset,
        level: "",
        page: CONTENT,
    },
    Topic { id: "game-type", name: "A game type", about: "Write, try, play", have: "Rules of your own, tried and played", icon: Icon::Rules, level: "", page: TYPES },
];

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
    News { id: "mouths", name: "Mouths that follow words", about: "From the line, or shaped by hand.", at: Seen::Read(CONTENT) },
];

/// Open a page of the guide.
pub(super) fn read(ui: &Ui, page: &str) {
    open_web(ui, page);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every topic is told apart, and its card has what it says.
    #[test]
    fn each_topic_has_its_own_name_and_says_what_comes_of_it() {
        for (n, a) in TOPICS.iter().enumerate() {
            assert!(!a.about.is_empty() && !a.have.is_empty() && a.page.starts_with("https://"), "{}", a.id);
            assert!(TOPICS[n + 1..].iter().all(|b| a.id != b.id && a.name != b.name), "{}", a.id);
        }
    }

    #[cfg(feature = "native")]
    #[test]
    fn what_is_new_opens_something_there_is() {
        for news in NEWS {
            match news.at {
                Seen::Shown(id) => assert!(crate::app::commands::catalogue::find(id).is_some(), "{id}"),
                Seen::Read(page) => assert!(page.starts_with("https://"), "{page}"),
            }
        }
    }
}
