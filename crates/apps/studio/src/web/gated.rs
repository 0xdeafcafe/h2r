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
        name: "The level's art as the game draws it",
        why: "the live light is the game's world, which the page does not read",
        instead: "the level's materials in their baked light as far as 128 MiB go, and its base maps for the rest, with its sky, fog, decals and plants, the models of its placements as far as 96 MiB go, and marks for the rest",
    },
    Gated {
        name: "The assistant",
        why: "a page cannot start the Claude or Codex on your computer, and has no safe place for a key",
        instead: "h2studio has it, with your own Claude or Codex",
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
        why: "a bake stops for the graphics card's answer after each of its many steps, which a page may not do, and only h2studio's game draws what it makes",
        instead: "a map made here has the light of its sun and its sky when it is built, and Light moves and adds the level's own lights",
    },
    Gated {
        name: "A plan drawn for a block-out, and a block-out walked in the game as it is drawn",
        why: "a plan is made into shapes by a program that runs beside Studio, and no game runs here",
        instead: "Tools > Block-out draws the shapes themselves, and Build puts them in the level",
    },
    Gated {
        name: "A structure of the game stood in a level, and a building moved by hand",
        why: "the structures come from a pack that a program on the computer cuts",
        instead: "Building makes one, stands it in a map made with File > New scenario, stands it elsewhere and takes it out again",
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
        instead: "Place puts down what is in the level. Ground is built into a map made with File > New scenario, and saves its land as a file for any other level",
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
        name: "A level made from a mesh, and a level's walls written out as one",
        why: "neither is made for the page yet",
        instead: "New scenario builds a level from its own ground, and Geometry changes the walls of one",
    },
    Gated {
        name: "Many colours of a level changed together",
        why: "their sheet is not made for the page yet",
        instead: "each is changed in its own place: in Sky, in Light and in its tag",
    },
    Gated {
        name: "The picture the game lists a level by",
        why: "the frame it is taken in is not made for the page yet",
        instead: "none",
    },
    Gated {
        name: "A camera, a marker or a bone put in its place over the model",
        why: "Steer in 3D is not made for the page yet",
        instead: "the tag's own fields take the numbers, and Pose a character moves a character's bones",
    },
    Gated {
        name: "Whether a level is ready to play, and where its bots can walk",
        why: "both come from the bots' own code, which is not in the page",
        instead: "none",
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
        name: "Words typed over a menu or a HUD of the game",
        why: "Strings, which keeps them in a package, is not made for the page yet",
        instead: "Menus and HUD shows each text's words in every language, and where else it is drawn",
    },
    Gated {
        name: "A HUD beside the game's own picture of it",
        why: "both the picture and the state are taken from a game that h2studio is paired with",
        instead: "Menus and HUD draws it at any state you set, and Before shows it without the edits",
    },
    Gated {
        name: "Playlists read from Live and published",
        why: "Live takes them from an admin who is signed in to h2studio",
        instead: "Playlists makes them, saves them into the package and gives you the file, which h2studio opens and publishes",
    },
    Gated {
        name: "A campaign's missions started, and levels of Halo and Halo 3 in it",
        why: "a page cannot start the game, and h2studio converts the levels of the other games",
        instead: "Campaigns puts the levels of your disc in order and sets what each is played on, and Skulls makes the sets",
    },
    Gated {
        name: "The values of every level's tags searched",
        why: "the search reads all of every map, more than the page can hold",
        instead: "All levels in the Library lists every level's tags, opens a level that has the one you want or brings it into yours, and the search looks through the open level's values",
    },
    Gated {
        name: "A package shared or played, and projects",
        why: "Live is reached from h2studio, a page cannot start the game, and a project is a folder on the computer",
        instead: "the package's page builds its levels for you to download, and exports it as a file h2studio opens",
    },
    Gated {
        name: "A new map in the place of another of its name",
        why: "h2studio keeps the one that made way, and a page has room for one of each name",
        instead: "New scenario takes another name, or the name of one that was deleted on Home",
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
        name: "Play and pair",
        why: "a page cannot start the game or reach one that runs",
        instead: "none",
    },
    Gated {
        name: "What a running game is doing",
        why: "its session, its objects, its physics and its times come from a game that h2studio started",
        instead: "none",
    },
    Gated {
        name: "Matches and missions run with no picture, and bots that are trained",
        why: "each is a game of its own, which a page cannot start",
        instead: "none",
    },
    Gated {
        name: "The game on a phone, a television, a headset or an Xbox",
        why: "a page cannot build and sign a program, install one or find the devices near you",
        instead: "h2studio has it under Tools > Devices",
    },
    Gated {
        name: "VR",
        why: "how a weapon is held is set against a game that runs in a headset",
        instead: "h2studio has it under Game > VR",
    },
    Gated {
        name: "Films and pictures of a game",
        why: "a game on the computer takes them, and keeps them in a folder there",
        instead: "none",
    },
    Gated {
        name: "Tags written out as files",
        why: "Extract fills a folder with files, and a page may write to none",
        instead: "a picture, a sound and a screen are downloaded from their own pages",
    },
    Gated {
        name: "A picture or a sound made by a script",
        why: "a script runs as a program of its own",
        instead: "the Picture and the Sound pages take a file",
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
        name: "Console",
        why: "a page cannot start a shell",
        instead: "the Log pane shows what was said and done",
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
        name: "The computer's clipboard",
        why: "the page is not wired to it",
        instead: "copying and pasting work inside the page",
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
        LinkPage::Session | LinkPage::Rendering | LinkPage::Objects | LinkPage::Profiler => "What a running game is doing",
        LinkPage::Vr => "VR",
        LinkPage::Devices => "The game on a phone, a television, a headset or an Xbox",
        LinkPage::Extract => "Tags written out as files",
        LinkPage::Films => "Films and pictures of a game",
        LinkPage::Strings => "Words typed over a menu or a HUD of the game",
        LinkPage::Make => "A picture or a sound made by a script",
        LinkPage::Git => "A package shared or played, and projects",
        LinkPage::GenerateLightmaps => "New baked light in a level",
        LinkPage::Training => "Matches and missions run with no picture, and bots that are trained",
        LinkPage::Home | LinkPage::Guide | LinkPage::Games | LinkPage::Packages | LinkPage::History | LinkPage::Shortcuts | LinkPage::NewPicture | LinkPage::Pose | LinkPage::Fonts | LinkPage::Settings | LinkPage::Kit => return None,
    })
}

/// The row of [`GATED`] named `name`.
pub fn find(name: &str) -> Option<&'static Gated> {
    GATED.iter().find(|g| g.name == name)
}
