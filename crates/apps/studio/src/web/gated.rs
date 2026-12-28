//! What the browser build leaves out, and why (docs/apps/studio-web/web-editor.md,
//! "Limits"). The **Not in the browser** pane shows this list, and each
//! menu item for a left-out part points at its row. A page shows these
//! words, so they name nothing only a reader of the code knows.

use crate::app::shell::LinkPage;

/// One part of Studio the browser build does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gated {
    /// What it is called in the native editor.
    pub name: &'static str,
    /// Why the browser build has no copy of it.
    pub why: &'static str,
    /// What stands in for it in the browser, if anything.
    pub instead: &'static str,
}

/// Every part the web build leaves out. The order is the pane's.
pub const GATED: &[Gated] = &[
    Gated {
        name: "Level checks",
        why: "the checks start games of their own, one after another, and the page runs one: the level you play",
        instead: "press Play and walk the level, or open Level checks in ick",
    },
    Gated {
        name: "Motion capture",
        why: "the browser build has no body tracking: the Mac finds the person in the picture",
        instead: "open Animate > New motion capture in the desktop editor, and use its clips here",
    },
    Gated {
        name: "Short films",
        why: "the browser build draws no film and writes no video",
        instead: "open Animate > New short film in the desktop editor",
    },
    Gated {
        name: "The level's art as the game draws it",
        why: "the live light is the game's world, which the page does not read",
        instead: "the level's materials in their baked light as far as 128 MiB go, and its base maps for the rest, with its sky, fog, decals and plants, the models of its placements as far as 96 MiB go, and marks for the rest",
    },
    Gated {
        name: "Assistant",
        why: "the browser cannot start Claude or Codex on your computer or use the system keychain",
        instead: "open Assistant in the desktop editor to edit the draft or a copy, compare Before and After and take changes back",
    },
    Gated {
        name: "A picture made from words, and a painted one as the game draws it",
        why: "a page cannot start the program that makes pictures, and the game's drawing there has the disc's pictures alone",
        instead: "the Picture page paints, brings a file in and saves into the package, and shows the paint plainly on what wears it",
    },
    Gated {
        name: "A model put together of pieces",
        why: "the pieces are read by Extract, which writes files on the computer",
        instead: "Bring in a model takes one from a file, and a thing can start from one in the game",
    },
    Gated {
        name: "New baked light in a level",
        why: "Lightmaps needs the desktop baker to show room progress. The baker waits for the graphics card between steps, which a browser page cannot do",
        instead: "a map made here has the light of its sun and its sky when it is built, and Light moves and adds the level's own lights",
    },
    Gated {
        name: "A plan drawn for a block-out, and a block-out that follows you as you draw while you walk it",
        why: "a plan is made into shapes by a program that runs beside Studio, and the game in the page takes new shapes only as it starts",
        instead: "Tools > Block-out draws the shapes themselves, Build puts them in the level, and Play walks it",
    },
    Gated {
        name: "A structure of the game stood in a level, and a building moved by hand",
        why: "the structures come from a pack that a program on the computer cuts",
        instead: "Building makes one, stands it in a map made with File > New, stands it elsewhere and takes it out again",
    },
    Gated {
        name: "Other clouds for a level the game gives some",
        why: "a level has one set of clouds, and those are in the game's own package, which h2studio changes",
        instead: "the World shows them. Any other level takes clouds of its own, and Build in the Skybox makes the level with them",
    },
    Gated {
        name: "Painting a texture on the level",
        why: "the page draws the level with the disc's pictures, so paint on it would not show",
        instead: "the Picture page paints any of its textures. Geometry works on the whole level, or on one part of a large one, and puts any of the level's materials on a face",
    },
    Gated {
        name: "Painting with things, and new ground in a level of the disc",
        why: "the things come from a list of what every map of the disc has, and only a map made here is built again",
        instead: "Place puts down what is in the level. Ground is built into a map made with File > New, and saves its land as a file for any other level",
    },
    Gated {
        name: "A Forge map made or changed",
        why: "Forge is not made for the page yet",
        instead: "Playlists plays the Forge maps of your packages",
    },
    Gated {
        name: "Levels and things of Halo and Halo 3",
        why: "h2studio makes them over from your discs of those games, and keeps them on the computer",
        instead: "what the levels of your Halo 2 disc have, and Bring in a model takes one from a file",
    },
    Gated {
        name: "Whether a level is ready to play, and where its bots can walk",
        why: "the desktop reads the whole level's shape for it in the background, which the page does not do",
        instead: "press Play and walk it, or play a round with bots, who find their way for themselves",
    },
    Gated {
        name: "What agents leave for you to review, and looks made from a concept",
        why: "they are the work of programs on the computer, which a page cannot start",
        instead: "none",
    },
    Gated {
        name: "The scene behind a menu, and the sheet of every screen",
        why: "the scene is the menu's level as the game's renderer draws it, and drawing every screen at once would hold the page up",
        instead: "Menus and HUD shows each screen as it moves, and Export downloads the one that is picked",
    },
    Gated {
        name: "A HUD beside the game's own picture of it",
        why: "the HUD's page does not read the game that plays in the page",
        instead: "Play shows the HUD in the game with your edits, and Menus and HUD draws it at any state you set",
    },
    Gated {
        name: "Playlists read from Live and published",
        why: "Live takes them from an admin who is signed in to h2studio",
        instead: "Playlists makes them, saves them into the package and gives you the file, which h2studio opens and publishes",
    },
    Gated {
        name: "A campaign started as one run, and levels of Halo and Halo 3 in it",
        why: "the page's game starts the one level that is open, and h2studio converts the levels of the other games",
        instead: "open a mission and press Play. Campaigns puts the levels of your disc in order and sets what each is played on",
    },
    Gated {
        name: "The values of every level's tags searched",
        why: "the search reads all of every map, more than the page can hold",
        instead: "All levels in the Library lists every level's tags, opens a level that has the one you want or brings it into yours, and the search looks through the open level's values",
    },
    Gated {
        name: "A package shared",
        why: "Live is reached from h2studio, and package folders here are in browser storage",
        instead: "Play starts the open level with the package's changes. The package's page builds its levels for you to download, and exports it as a file h2studio opens",
    },
    Gated {
        name: "A new map in the place of another of its name",
        why: "h2studio keeps the one that made way, and a page has room for one of each name",
        instead: "New level takes another name, or the name of one that was deleted on Home",
    },
    Gated {
        name: "Saving over the source",
        why: "a page cannot write the visitor's files",
        instead: "File > Save patched copy downloads <map>.edited.map",
    },
    Gated {
        name: "The check for the original Xbox as you change a level",
        why: "it lays the whole level out again each time, which takes some four times the level's size in memory",
        instead: "File > Export map for the original Xbox does it when you ask, and lists the same things before you save the file",
    },
    Gated {
        name: "Forge, a match of bots alone, and a game that runs elsewhere",
        why: "the game in the page plays the open level as a walk, a round or by itself, and a page cannot reach a game on this computer or a device",
        instead: "Play starts the open level in the page itself, with you and up to 15 bots in it",
    },
    Gated {
        name: "Profiler",
        why: "it records over the desktop's link to a game, which the game in the page does not have",
        instead: "the status bar says how many pictures a second the game in the page makes. Game > Inspect > Profiler in the desktop app records a game",
    },
    Gated {
        name: "Running game",
        why: "its pages read the desktop's link to a game, which the game in the page does not have",
        instead: "open Game > Inspect > Running game in the desktop app to inspect a session, find an object or check drawing passes and memory use",
    },
    Gated {
        name: "Bots and training",
        why: "the browser cannot start the games that train bots and test levels",
        instead: "open Tools > Bots and training in the desktop app to test a step against a kept bot, play matches on a level or try superbounces",
    },
    Gated {
        name: "Devices",
        why: "the browser cannot pair your devices, sign the game or install it",
        instead: "open Tools > Devices in the desktop app for pairing, signing, setup checks, game logs, frame times and memory",
    },
    Gated {
        name: "VR",
        why: "the browser cannot connect to the running game to read headset pictures or frame times",
        instead: "open Controls > Headset for cursor size. Use Game > Inspect > VR in the desktop app for weapon grips, comfort and frame times",
    },
    Gated {
        name: "Films and pictures of a game",
        why: "the game keeps films, screenshots and clips on this computer",
        instead: "open Captures in h2studio to watch a film, change cameras or trim a clip",
    },
    Gated {
        name: "Tags written out as files",
        why: "Extract writes the picked tags into a folder on your computer",
        instead: "use Extract in h2studio for a folder, or download a picture, sound or screen from its own page",
    },
    Gated {
        name: "Picture AI and Make from code",
        why: "the programs that make pictures, materials and sounds need the desktop app",
        instead: "preview a file in New picture or bring audio into Sound. Desktop Make also starts voices, levels, tags, game types and models",
    },
    Gated {
        name: "A character of another level posed, and a sky or a level behind him",
        why: "the page holds the open level alone, and those are read from the rest of the disc",
        instead: "the characters of the open level, before a studio's wall, a colour or nothing",
    },
    Gated {
        name: "Word of a job that ends while the tab is hidden",
        why: "a browser stops drawing a hidden tab, so the page sees the end once you are back",
        instead: "a window that is in view behind another is told, and Tools > Settings says of which jobs",
    },
    Gated {
        name: "Agent API socket",
        why: "a page cannot listen for other programs",
        instead: "the same methods answer inside the page",
    },
    Gated {
        name: "Terminal and Director",
        why: "a page has no shell, and the Director leads a game over the desktop's link",
        instead: "the Console runs commands in the game that plays, and the Log pane shows what was said and done",
    },
    Gated {
        name: "Recording a sound",
        why: "the page has no microphone",
        instead: "File > Open a sound and Import take a WAV or a FLAC",
    },
    Gated {
        name: "Announcer voice and image generation",
        why: "they call a voice service and a program on the computer",
        instead: "none",
    },
    Gated {
        name: "Screenshots and scripted input",
        why: "the test engine that takes them is not in the page",
        instead: "none",
    },
    Gated {
        name: "Windows outside the main window",
        why: "the page has one canvas",
        instead: "panes dock inside it",
    },
    Gated {
        name: "The browser's own keys",
        why: "the browser may keep the keys that open, close and change its own tabs",
        instead: "a tab's cross closes it, and the middle button does too",
    },
    Gated {
        name: "Clipboard access outside a browser command",
        why: "the page exchanges text when the browser sends Copy, Cut or Paste",
        instead: "focus the field or pane and use the browser’s clipboard shortcuts",
    },
    Gated {
        name: "Getting ready",
        why: "the page reads the tags of every level only when they are asked for",
        instead: "the Library reads them when you press Read every level, and says how far it is",
    },
    Gated {
        name: "The layout from visit to visit",
        why: "h2studio keeps its panes in a file on the computer",
        instead: "the default panes every visit; Window > Reset the panes brings them back",
    },
];

/// The row that says why link page `page` is not in the browser. None for one
/// the browser has, and for the component kit, which is for whoever builds ick.
pub fn of_page(page: LinkPage) -> Option<&'static Gated> {
    find(match page {
        LinkPage::Session | LinkPage::Rendering | LinkPage::Objects => "Running game",
        LinkPage::Profiler => "Profiler",
        LinkPage::Vr => "VR",
        LinkPage::Devices => "Devices",
        LinkPage::Extract => "Tags written out as files",
        LinkPage::Films => "Films and pictures of a game",
        LinkPage::Mocap => "Motion capture",
        LinkPage::ShortFilm => "Short films",
        LinkPage::Make => "Picture AI and Make from code",
        LinkPage::GenerateLightmaps => "New baked light in a level",
        LinkPage::Training => "Bots and training",
        LinkPage::LevelChecks => "Level checks",
        LinkPage::GettingReady => "Getting ready",
        LinkPage::Home | LinkPage::Guide | LinkPage::Games | LinkPage::History | LinkPage::Shortcuts | LinkPage::NewPicture | LinkPage::Pose | LinkPage::Fonts | LinkPage::Controls | LinkPage::Strings | LinkPage::Settings | LinkPage::Kit => return None,
    })
}

/// The row of [`GATED`] named `name`.
pub fn find(name: &str) -> Option<&'static Gated> {
    GATED.iter().find(|g| g.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn training_points_to_the_desktop_tool() {
        let page = LinkPage::Training;
        let row = of_page(page).expect("Training needs local games");
        assert_eq!(row.name, page.title());
        assert!(row.instead.contains("Tools > Bots and training"));
    }
}
