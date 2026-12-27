//! The window's pages by name: what a tab holds and what a link opens.
//! It names nothing of [`App`], so the browser build has the same pages
//! (docs/apps/studio-web/viewport-desk.md, "The shell"); what each opens
//! and draws is `shell::view`'s.
//!
//! [`App`]: crate::app::App

use map::TagId;

/// What a tab holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Doc {
    /// The open map: its placements, in the Scenario tool.
    Map,
    /// The playlist file open in the Playlists tool.
    Playlists,
    /// The screen shown in the UI Screens tool.
    Ui,
    /// The map open in the HUD tool.
    Hud,
    /// The game type script in the script editor (`app::rules_edit`).
    Rules,
    /// The voice open in the voice document (`app::voices`): the id is
    /// `Voices::doc`, the pane `Voices::pane`.
    Voice,
    /// The Forge map variant open as a document (`app::forge_variants`).
    Forge,
    /// The skull sets (`app::game_setup::skulls`): a tab of its own, open
    /// with no set in it until one is picked (docs/apps/studio/game-setup.md).
    Skulls,
    /// The campaigns (`app::game_setup::campaign`), a tab of its own.
    Campaigns,
    /// Game content (`app::game_setup::game_content`): the game types, one
    /// `.rules` file each, a tab of its own while `game_setup.hub` holds
    /// it.
    GameContent,
    /// The focused package manifest and its items.
    Package,
    /// A tag of the open map, in the editor its group gets.
    Tag(TagId),
    /// A package item shown from its authored source before it is in a map.
    SourceAsset(usize),
    /// A material of our own, by its number in `App::shader_graphs`.
    Material(u64),
    /// A sound on the Sound screen, by its number in `App::mixes`.
    Sound(u64),
}

/// A page of the window: what the strip offers and the body shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The level's viewport and its tools. Pinned after Home while
    /// a level is open, and the strip never closes it (File > Close
    /// scenario does). The map's tab is this page.
    World,
    /// A tag of the library shown on its own: with no level open, the one
    /// tag the sidebar opened, in the Bench. It has no tab of its own and
    /// leaves with the chain's link.
    Tag,
    /// The open level's scripts.
    Scripts,
    /// The open level's cinematics.
    Cinematics,
    /// A page a link of the chain opens, with no document tab of its own.
    Link(LinkPage),
    /// An open document other than the map.
    Doc(Doc),
}

/// A page one kind of chain link opens: one of each, kept in the strip
/// from its first open until it is closed, and showing the link it was
/// left on when it comes back ([`App::open_page`]). Each opens with
/// nothing to show (no game paired, no headset, no film) and says so on
/// the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkPage {
    /// Home (`home:Home`; docs/apps/studio/home.md): where a
    /// level or a package is picked. Open at every launch, and the page
    /// the window falls back to when nothing else is open.
    Home,
    /// The VR editor (`game:vr`).
    Vr,
    /// The paired game's session (`game:session`).
    Session,
    /// The paired game's renderer (`game:rendering`).
    Rendering,
    /// The paired game's objects and memory (`game:objects`).
    Objects,
    /// The paired game's frames, what took the time in them, and the
    /// recordings kept (`game:profiler`; docs/apps/studio/design/profiler.md).
    Profiler,
    /// Device builds (`devices:builds`).
    Devices,
    /// The Halo 1, Halo 3 and Campaign Evolved conversions
    /// (`imports:Imports`; docs/apps/studio/imports.md).
    Imports,
    /// The disc folder's games and the packages: sources with their maps
    /// (`games:Games`; docs/apps/studio/home.md, "Games").
    Games,
    /// A character posed by hand (`pose:Pose`; docs/apps/studio/pose-studio.md).
    Pose,
    /// The Extract tool: tags out as standard files (`extract:Extract`;
    /// docs/apps/studio/extract.md).
    Extract,
    /// Films and screenshots (`films:`, `film:`, `shot:`).
    Films,
    /// The write target's packages (`pkg:<target>`).
    Packages,
    /// The string tables (`text:Text`).
    Strings,
    /// The font editor (`font:Fonts`).
    Fonts,
    /// The standalone bitmap list, canvas and inspector (`tool:textures`).
    Textures,
    /// Make's makers (`tool:make`; docs/apps/studio/asset-makers.md).
    Make,
    /// The image editor on a bitmap's slot (`tool:image-editor`).
    ImageEditor,
    /// The model editor on the section in edit mode (`tool:model-editor`).
    ModelEditor,
    /// The project's history (`tool:history`).
    History,
    /// The Clouds editor (`tool:clouds`).
    Clouds,
    /// The keyboard shortcuts (`tool:shortcuts`).
    Shortcuts,
    /// The New picture tool (`tool:new-asset`; docs/apps/studio/new-asset.md).
    NewPicture,
    /// Generate lightmaps: the bake queue's setup and progress (`tool:generate-lightmaps`).
    GenerateLightmaps,
    /// Bots and training (`tool:training`;
    /// docs/apps/studio/design/training.md).
    Training,
    /// The component kit, every part in every state (`tool:kit`).
    Kit,
}

impl LinkPage {
    pub const ALL: [LinkPage; 26] = [
        LinkPage::Home,
        LinkPage::Vr,
        LinkPage::Session,
        LinkPage::Rendering,
        LinkPage::Objects,
        LinkPage::Profiler,
        LinkPage::Devices,
        LinkPage::Imports,
        LinkPage::Games,
        LinkPage::Pose,
        LinkPage::Extract,
        LinkPage::Films,
        LinkPage::Packages,
        LinkPage::Strings,
        LinkPage::Fonts,
        LinkPage::Textures,
        LinkPage::Make,
        LinkPage::ImageEditor,
        LinkPage::ModelEditor,
        LinkPage::History,
        LinkPage::Clouds,
        LinkPage::Shortcuts,
        LinkPage::NewPicture,
        LinkPage::GenerateLightmaps,
        LinkPage::Training,
        LinkPage::Kit,
    ];

    /// Its key in `shell.tabs` and [`App::open_page`].
    pub fn key(self) -> &'static str {
        match self {
            LinkPage::Home => "home",
            LinkPage::Vr => "vr",
            LinkPage::Session => "session",
            LinkPage::Rendering => "rendering",
            LinkPage::Objects => "objects",
            LinkPage::Profiler => "profiler",
            LinkPage::Devices => "devices",
            LinkPage::Imports => "imports",
            LinkPage::Games => "games",
            LinkPage::Pose => "pose",
            LinkPage::Extract => "extract",
            LinkPage::Films => "films",
            LinkPage::Packages => "packages",
            LinkPage::Strings => "strings",
            LinkPage::Fonts => "fonts",
            LinkPage::Textures => "textures",
            LinkPage::Make => "make",
            LinkPage::ImageEditor => "image-editor",
            LinkPage::ModelEditor => "model-editor",
            LinkPage::History => "history",
            LinkPage::Clouds => "clouds",
            LinkPage::Shortcuts => "shortcuts",
            LinkPage::NewPicture => "new-asset",
            LinkPage::GenerateLightmaps => "generate-lightmaps",
            LinkPage::Training => "training",
            LinkPage::Kit => "kit",
        }
    }

    pub fn from_key(key: &str) -> Option<LinkPage> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    /// A pinned link stays in the strip even with another page open.
    pub fn close_off(self) -> Option<&'static str> {
        (self == LinkPage::Home).then_some("Home is pinned and cannot be closed")
    }

    /// Its name in the strip.
    pub fn title(self) -> &'static str {
        match self {
            LinkPage::Home => "Home",
            LinkPage::Vr => "VR",
            LinkPage::Session => "Session",
            LinkPage::Rendering => "Rendering",
            LinkPage::Objects => "Objects",
            LinkPage::Profiler => "Profiler",
            LinkPage::Devices => "Devices",
            LinkPage::Imports => "Imports",
            LinkPage::Games => "Games",
            LinkPage::Pose => "Pose",
            LinkPage::Extract => "Extract",
            LinkPage::Films => "Captures",
            LinkPage::Packages => "Changes",
            LinkPage::Strings => "Strings",
            LinkPage::Fonts => "Fonts",
            LinkPage::Textures => "Textures",
            LinkPage::Make => "Make",
            LinkPage::ImageEditor => "Image editor",
            LinkPage::ModelEditor => "Model editor",
            LinkPage::History => "History",
            LinkPage::Clouds => "Clouds",
            LinkPage::Shortcuts => "Keyboard shortcuts",
            LinkPage::NewPicture => "New picture",
            LinkPage::GenerateLightmaps => "Generate lightmaps",
            LinkPage::Training => "Bots and training",
            LinkPage::Kit => "Component kit",
        }
    }
}
