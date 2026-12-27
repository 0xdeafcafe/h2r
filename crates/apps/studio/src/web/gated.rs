//! What the browser build leaves out, and why (docs/apps/studio-web/web-editor.md,
//! "Limits"). The **Not in the browser** pane shows this list, and each
//! menu item for a left-out part points at its row. A page shows these
//! words, so they name nothing only a reader of the code knows.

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

/// The tools of [`TOOLS_ROW`], as the Tools menu lists them.
pub const TOOLS: [&str; 2] = ["Playlists", "Modeling"];

/// The row of [`GATED`] that [`TOOLS`] point at.
pub const TOOLS_ROW: &str = "Playlists and Modeling tools";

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
        name: "Block-out and baked light in a level",
        why: "each has a document of its own that reads and writes files beside the map",
        instead: "the level's placements, areas, collision and paths are drawn and edited",
    },
    Gated {
        name: "Standing a building in a level",
        why: "it stands in a map made in h2studio, which builds that map again out of the whole disc",
        instead: "Building makes one, changes it and keeps its file, or downloads it for h2studio",
    },
    Gated {
        name: "A sky and its clouds put in a map, and other clouds for a level the game gives some",
        why: "both are tags that h2studio puts in the map as it builds one",
        instead: "the Skybox makes the sky, with pieces of every level's sky on your disc, and gives a level clouds with depth. This browser keeps them for h2studio to build",
    },
    Gated {
        name: "Painting a texture on the level, and a part's own tool panel",
        why: "the page draws the level with the disc's pictures, so paint on it would not show, and the panel is h2studio's older one",
        instead: "the Picture page paints any of its textures. Geometry works on the whole level, or on one part of a large one with the keys, and puts any of the level's materials on a face",
    },
    Gated {
        name: "Painting with things, and building the ground into the map",
        why: "both read every map of the disc",
        instead: "Place puts down what is in the level, and Ground saves its land as a file for h2studio",
    },
    Gated {
        name: "The scene behind a menu, new screen tags and the sheet of every screen",
        why: "the scene is the menu's level as the game's renderer draws it, and a new screen is built into the menu's map",
        instead: "Menus and HUD shows each screen as it moves, and Export downloads the one that is picked",
    },
    Gated {
        name: "Words typed over a menu or a HUD of the game",
        why: "a string is written to a package on the computer",
        instead: "Menus and HUD shows each text's words in every language, and where else it is drawn",
    },
    Gated {
        name: "A HUD beside the game's own picture of it",
        why: "both the picture and the state are taken from a game that h2studio is paired with",
        instead: "Menus and HUD draws it at any state you set, and Before shows it without the edits",
    },
    Gated {
        name: TOOLS_ROW,
        why: "each keeps its work in files on the computer, or its page is not built for the browser yet",
        instead: "their tags open from the Library",
    },
    Gated {
        name: "A campaign's missions started, and levels of Halo and Halo 3 in it",
        why: "a page cannot start the game, and h2studio converts the levels of the other games",
        instead: "Campaigns puts the levels of your disc in order and sets what each is played on, and Skulls makes the sets",
    },
    Gated {
        name: "The values of every level's tags searched, and a tag of another level brought in",
        why: "the search reads all of every map, more than the page can hold, and a tag is brought in as h2studio builds the level",
        instead: "All levels in the Library lists every level's tags and opens a level that has the one you want, and the search looks through the open level's values",
    },
    Gated {
        name: "A package built, shared or played, and projects",
        why: "a build reads the whole disc, Live is reached from h2studio, and a project is a folder on the computer",
        instead: "the package's page and Tools > Changes make it and export it, and h2studio opens the file",
    },
    Gated {
        name: "Saving over the source",
        why: "a page cannot write the visitor's files",
        instead: "File > Save patched copy downloads <map>.edited.map",
    },
    Gated {
        name: "Play and pair",
        why: "a page cannot start the game or reach one that runs",
        instead: "none",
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
        name: "A sound put into the game",
        why: "a package's build does that, and it reads the whole disc",
        instead: "File > Save the sound downloads the finished WAV",
    },
    Gated {
        name: "Playing on a phone, an Apple TV, a Quest or an Xbox",
        why: "a page can't reach your devices, nor build and sign the game for one",
        instead: "ick on a computer has a Devices page that does it",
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

/// The row of [`GATED`] named `name`.
pub fn find(name: &str) -> Option<&'static Gated> {
    GATED.iter().find(|g| g.name == name)
}
