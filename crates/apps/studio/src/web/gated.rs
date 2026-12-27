//! What the browser build leaves out, and why (docs/apps/studio-web/web-editor.md,
//! "Limits"). The shell shows this list in its **Not in the browser**
//! panel, and each menu item for a left-out part points at its row.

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

/// The level's art, the HUD editor and every other part the web build
/// leaves out. The order is the panel's.
pub const GATED: &[Gated] = &[
    Gated {
        name: "The level's art",
        why: "the disc worker's read of a level leaves out its models, textures and light, and the sky and the lit objects draw through the game's renderer (docs/apps/studio-web/viewport-desk.md, \"The picture\")",
        instead: "Tools > Scenario draws the level's shape in grey, with its placements, volumes and gizmo",
    },
    Gated {
        name: "Saving a level",
        why: "the copy that is saved is the map with the tag document's changes, and a level's changes are the scenario document's",
        instead: "they stay in the page until another map opens",
    },
    Gated {
        name: "Block-out, cinematics, encounters and lighting in a level",
        why: "each has a document of its own that reads and writes files beside the map",
        instead: "the level's placements, areas, collision and paths are drawn and edited",
    },
    Gated {
        name: "HUD editor",
        why: "its panel is part of the native editor; hud-edit itself builds for the browser",
        instead: "the HUD's tags open in Tag data",
    },
    Gated {
        name: "Scripts, Playlists, UI Screens, Textures, Modeling, Animation and Sound tools",
        why: "their panels are part of the native editor, and the open map's file has only the bytes the tag and scenario documents read (docs/apps/studio-web/studio-crates.md, \"Opening a map in a document\")",
        instead: "their tags open in Tag data",
    },
    Gated {
        name: "Game types",
        why: "the script's language, check and scenarios are the rules crate, which builds for the browser, but its editor reads and watches files and its screen is drawn from the native editor (docs/apps/studio/design/game-types.md, \"In a browser\")",
        instead: "h2 rules checks and runs a script, and the VS Code extension edits one",
    },
    Gated {
        name: "Packages and projects",
        why: "the page has no way to put a package folder in its files yet",
        instead: "the disc's maps, opened from File > Open disc image or Open game folder",
    },
    Gated {
        name: "Native file dialogs",
        why: "rfd opens the desktop's dialogs",
        instead: "the browser's file and folder pickers, or a disc image, folder or .map dropped on the window",
    },
    Gated {
        name: "Saving over the source",
        why: "a page cannot write the visitor's files",
        instead: "File > Save patched copy downloads <map>.edited.map",
    },
    Gated {
        name: "Play and pair",
        why: "starts the game with std::process::Command and talks to it over a Unix socket; libc::kill checks it",
        instead: "none",
    },
    Gated {
        name: "Agent API socket",
        why: "a Unix socket server on its own thread; a page has neither",
        instead: "the same methods answer inside the page (h2_web::api)",
    },
    Gated {
        name: "Console",
        why: "portable-pty starts a shell",
        instead: "none",
    },
    Gated {
        name: "Sound audition",
        why: "plays through cpal",
        instead: "none",
    },
    Gated {
        name: "Announcer voice and image generation",
        why: "ureq with TLS for the voice service, and the Codex CLI through std::process::Command",
        instead: "none",
    },
    Gated {
        name: "Screenshots and scripted input",
        why: "Dear ImGui's test engine is native-only",
        instead: "none",
    },
    Gated {
        name: "Windows outside the main window",
        why: "Dear ImGui in the browser draws one canvas: no multi-viewport",
        instead: "panels dock inside the page",
    },
    Gated {
        name: "Clipboard",
        why: "dear-imgui-rs 0.23 wires no clipboard on wasm32",
        instead: "copying works inside the page",
    },
    Gated {
        name: "Saved layout",
        why: "the native editor keeps its layout in an ini file on disk",
        instead: "the default layout every visit; View > Reset layout restores it",
    },
];

/// The row of [`GATED`] named `name`.
pub fn find(name: &str) -> Option<&'static Gated> {
    GATED.iter().find(|g| g.name == name)
}
