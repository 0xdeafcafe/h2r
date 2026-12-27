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
pub const TOOLS: [&str; 6] = ["Scripts", "Playlists", "UI Screens", "Textures", "Modeling", "Animation"];

/// The row of [`GATED`] that [`TOOLS`] point at.
pub const TOOLS_ROW: &str = "Scripts, Playlists, UI Screens, Textures, Modeling and Animation tools";

/// The HUD editor and every other part the web build leaves out. The order
/// is the pane's.
pub const GATED: &[Gated] = &[
    Gated {
        name: "The level's art as the game draws it",
        why: "its materials are programs the page does not compile, and its own sky, objects, decals and plants are drawn by the game's renderer",
        instead: "the level's surfaces by their textures and their baked light, with its placements as marks",
    },
    Gated {
        name: "A picture and an animation on their own pages",
        why: "their editors are not built for the page yet",
        instead: "the tag's form, its bytes and what uses it, with a picture in its Preview pane",
    },
    Gated {
        name: "A model's Shape, Bumps, Wrap and Bring clips",
        why: "what they make is a new tag, which a package's build adds to a map, or the pane is not built for the page yet",
        instead: "the Model page's Looks, Damage and Clips",
    },
    Gated {
        name: "Block-out, cinematics and baked light in a level",
        why: "each has a document of its own that reads and writes files beside the map",
        instead: "the level's placements, areas, collision and paths are drawn and edited",
    },
    Gated {
        name: "Standing a building in a level",
        why: "it stands in a map made in h2studio, which builds that map again out of the whole disc",
        instead: "Building makes one, changes it and keeps its file, or downloads it for h2studio",
    },
    Gated {
        name: "The pieces of the game's skies, and the clouds with depth",
        why: "a piece is cut from a level of the disc, which the page is never sent whole, and the clouds are a tag that h2studio puts in the map",
        instead: "the Skybox has what is painted in a sky, its colours, its moons, its clouds and its day, and the pieces that are meshes of your own",
    },
    Gated {
        name: "Painting a texture on the level, and a part's own tool panel",
        why: "a texture is painted in the Picture editor's documents, and the panel is h2studio's older one",
        instead: "Geometry works on the whole level, or on one part of a large one with the keys, and puts any of the level's materials on a face",
    },
    Gated {
        name: "A light with a look of its own",
        why: "it is a new tag, which a package's build adds to a map",
        instead: "Light puts down any light the level has, and changes how they shine",
    },
    Gated {
        name: "Painting with things, and building the ground into the map",
        why: "both read every map of the disc",
        instead: "Place puts down what is in the level, and Ground saves its land as a file for h2studio",
    },
    Gated {
        name: "HUD editor",
        why: "its page is not built for the browser yet",
        instead: "the HUD's tags open from the Library",
    },
    Gated {
        name: TOOLS_ROW,
        why: "each keeps its work in files on the computer, or its page is not built for the browser yet",
        instead: "their tags open from the Library",
    },
    Gated {
        name: "A game type's presets and map setup",
        why: "the presets as forms, and Firefight's and Siege's places on a map, are kept with the packages of h2studio",
        instead: "the script holds its presets as text, and its options, its check and its scenarios are beside it",
    },
    Gated {
        name: "Every map's tags at once",
        why: "the Library's index of every map is built from files extracted from the disc",
        instead: "the Library lists the open map's tags, and the ones you changed",
    },
    Gated {
        name: "A package built, shared or played, and projects",
        why: "a build reads the whole disc, Live is reached from h2studio, and a project is a folder on the computer",
        instead: "the package's page and Tools > Changes make it and export it, and h2studio opens the file",
    },
    Gated {
        name: "A value for one level alone",
        why: "it is kept in a package, and a tag's edits here go into the copy of the map",
        instead: "an edit changes the tag wherever the map uses it",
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
        name: "Every take of a sound, its levels and its lip movements",
        why: "their page is not built for the browser yet",
        instead: "a sound's Preview pane plays its first take, and Edit on tracks opens it",
    },
    Gated {
        name: "A sound put into the game",
        why: "a package's build does that, and it reads the whole disc",
        instead: "File > Save the sound downloads the finished WAV",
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
        why: "the browser may keep Ctrl or Cmd W, T, N and Tab for its own tabs",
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
