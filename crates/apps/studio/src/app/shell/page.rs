//! The window's pages by name: what a tab holds and what a link opens.
//! It names nothing of [`App`], so the browser build has the same pages
//! (docs/apps/studio-web/viewport-desk.md, "The shell"); what each opens
//! and draws is `shell::view`'s.
//!
//! [`App`]: crate::app::App

use map::TagId;

use crate::app::graph::Address;
#[cfg(feature = "native")]
use crate::app::ToolKind;

/// The film browser's address kind (`films:library`).
pub const LIBRARY: &str = "films";
/// The player's address kind (`film:<path>`).
pub const FILM: &str = "film";
/// The screenshot viewer's address kind (`shot:<path>`).
pub const SHOT: &str = "shot";
/// The browser's address rest.
pub const LIBRARY_REST: &str = "library";

/// Whether an address kind is a film's or a screenshot's.
pub fn is_film_kind(kind: &str) -> bool {
    matches!(kind, LIBRARY | FILM | SHOT)
}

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
    /// The page a link to `address` opens, if it opens one. A face of the
    /// game (`game:face/...`) opens none: it is the inspector's, on the
    /// Bench of the page in front.
    pub fn of(address: &Address) -> Option<LinkPage> {
        let Address::Other { kind, rest } = address else {
            return None;
        };
        Some(match (kind.as_str(), rest.as_str()) {
            ("home", _) => LinkPage::Home,
            ("game", "vr") => LinkPage::Vr,
            ("game", "session") => LinkPage::Session,
            ("game", "rendering") => LinkPage::Rendering,
            ("game", "objects") => LinkPage::Objects,
            ("game", "profiler") => LinkPage::Profiler,
            ("devices", _) => LinkPage::Devices,
            ("imports", _) => LinkPage::Imports,
            ("games", _) => LinkPage::Games,
            ("pose", _) => LinkPage::Pose,
            ("extract", _) => LinkPage::Extract,
            ("pkg", _) => LinkPage::Packages,
            ("text", _) => LinkPage::Strings,
            ("font", _) => LinkPage::Fonts,
            ("tool", "textures") => LinkPage::Textures,
            ("tool", "make") => LinkPage::Make,
            ("tool", "image-editor") => LinkPage::ImageEditor,
            ("tool", "model-editor") => LinkPage::ModelEditor,
            ("tool", "history") => LinkPage::History,
            ("tool", "clouds") => LinkPage::Clouds,
            ("tool", "shortcuts") => LinkPage::Shortcuts,
            ("tool", "new-asset") => LinkPage::NewPicture,
            ("tool", "generate-lightmaps") => LinkPage::GenerateLightmaps,
            ("tool", "training") => LinkPage::Training,
            ("tool", "kit") => LinkPage::Kit,
            (k, _) if is_film_kind(k) => LinkPage::Films,
            _ => return None,
        })
    }

    /// The address it opens on the first time (`package` names the write
    /// target, for the packages).
    pub fn address(self, package: &str) -> Address {
        let other = |kind: &str, rest: &str| Address::Other { kind: kind.into(), rest: rest.into() };
        match self {
            LinkPage::Home => other("home", "Home"),
            LinkPage::Vr => other("game", "vr"),
            LinkPage::Session => other("game", "session"),
            LinkPage::Rendering => other("game", "rendering"),
            LinkPage::Objects => other("game", "objects"),
            LinkPage::Profiler => other("game", "profiler"),
            LinkPage::Devices => other("devices", "builds"),
            LinkPage::Imports => other("imports", "Imports"),
            LinkPage::Games => other("games", "Games"),
            LinkPage::Pose => other("pose", "Pose"),
            LinkPage::Extract => other("extract", "Extract"),
            LinkPage::Films => other(LIBRARY, LIBRARY_REST),
            LinkPage::Packages => other("pkg", package),
            LinkPage::Strings => other("text", "Text"),
            LinkPage::Fonts => other("font", "Fonts"),
            LinkPage::Make => other("tool", "make"),
            LinkPage::Textures => other("tool", "textures"),
            LinkPage::ImageEditor => other("tool", "image-editor"),
            LinkPage::ModelEditor => other("tool", "model-editor"),
            LinkPage::History => other("tool", "history"),
            LinkPage::Clouds => other("tool", "clouds"),
            LinkPage::Shortcuts => other("tool", "shortcuts"),
            LinkPage::NewPicture => other("tool", "new-asset"),
            LinkPage::GenerateLightmaps => other("tool", "generate-lightmaps"),
            LinkPage::Training => other("tool", "training"),
            LinkPage::Kit => other("tool", "kit"),
        }
    }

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
        (self == LinkPage::Home).then_some("Start is pinned and cannot be closed")
    }

    /// Its name in the strip.
    pub fn title(self) -> &'static str {
        match self {
            LinkPage::Home => "Start",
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

/// Where a deep link goes (`App::go`).
#[derive(Clone, Debug, PartialEq)]
pub enum Dest {
    /// A page or an item by its key (`App::open_page`).
    Key(String),
    /// A document's tab: brought forward when open, else opened.
    Doc(Doc),
    /// A tag (`tag:<group>:<path>`) with one of its fields shown: a
    /// Problems row's finding.
    Field { asset: String, field: String },
    /// The page a tool's document is on (`shell::view::tool_key`).
    #[cfg(feature = "native")]
    Tool(ToolKind),
    /// World in front, for a route that edits the level
    /// (`App::open_world`).
    Level,
    /// One hop along the chain on a lens (`App::hop_to`).
    Hop { address: Address, lens: String },
}

/// A tab menu's batch close (`App::batch_close`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseBatch {
    Others,
    Right,
    Saved,
}

/// Tab names told apart: a name two tabs share gains the nearest part of
/// its key that differs from the others' (`kit · test` beside
/// `kit · other`), so two tags of one name, or one tag of two groups,
/// read apart. A name no other tab shares stays as it is.
pub fn told_apart(names: &[String], keys: &[String]) -> Vec<String> {
    let parts = |key: &str| key.split([':', '\\', '/']).filter(|p| !p.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let parts: Vec<_> = keys.iter().map(|k| parts(k)).collect();
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let twins: Vec<_> = (0..names.len()).filter(|&j| j != i && names[j] == *name).collect();
            if twins.is_empty() {
                return name.clone();
            }
            let mine = &parts[i];
            // The part nearest the end, counted from the end, where every
            // twin's key differs from this one, else where one of them does.
            let differ = |j: usize, back: usize| {
                let theirs = &parts[j];
                theirs.len() < back || theirs[theirs.len() - back] != mine[mine.len() - back]
            };
            let differs = (1..=mine.len())
                .find(|&back| twins.iter().all(|&j| differ(j, back)))
                .or_else(|| (1..=mine.len()).find(|&back| twins.iter().any(|&j| differ(j, back))));
            match differs.map(|back| &mine[mine.len() - back]) {
                Some(part) if part != name => format!("{name} \u{b7} {part}"),
                _ => name.clone(),
            }
        })
        .collect()
}
