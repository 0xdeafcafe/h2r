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
    /// A new vehicle, weapon or skybox and its steps, by its number in
    /// `App::asset_docs`.
    Asset(u64),
}

/// A page of the window: what the strip offers and the body shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The level's viewport and its tools. Pinned after Home while
    /// a level is open, and the strip never closes it (File > Close
    /// scenario does). The map's tab is this page.
    World,
    /// A tag of the library shown on its own: with no level open, the one
    /// tag the Library opened, in the Bench. It has no tab of its own and
    /// leaves with the chain's link.
    Tag,
    /// The open level's scripts.
    Scripts,
    /// The open level's cinematics.
    Cinematics,
    /// The open level's sky, piece by piece (docs/apps/studio/design/skybox.md).
    Sky,
    /// A page a link of the chain opens, with no document tab of its own.
    Link(LinkPage),
    /// An open document other than the map.
    Doc(Doc),
}

impl Page {
    /// Home and the level begin the strip, and stay there.
    pub(crate) fn stays_first(self) -> bool {
        matches!(self, Page::World | Page::Link(LinkPage::Home))
    }
}

/// The strip's `pages` as the player set them out: Home and the level, then
/// `order`'s, then those opened since.
pub(crate) fn arranged(mut pages: Vec<Page>, order: &[Page]) -> Vec<Page> {
    if !order.is_empty() {
        pages.sort_by_key(|page| match order.iter().position(|p| p == page) {
            _ if page.stays_first() => (0, 0),
            Some(at) => (1, at),
            None => (2, 0),
        });
    }
    pages
}

/// `pages` with `page` put in the gap `slot`, counted with it still where it
/// is. As they are when it stays first.
pub(crate) fn moved(mut pages: Vec<Page>, page: Page, slot: usize) -> Vec<Page> {
    if let Some(from) = pages.iter().position(|p| *p == page).filter(|_| !page.stays_first()) {
        pages.remove(from);
        let first = pages.iter().filter(|p| p.stays_first()).count();
        pages.insert((slot - usize::from(slot > from)).clamp(first, pages.len()), page);
    }
    pages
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
    /// The disc being read the first time, level by level
    /// (`disc:getting-ready`; docs/apps/studio/home.md). Its tab opens and
    /// closes with the reading.
    GettingReady,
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
    /// The guide, on one of its pages (`guide:sound`): Getting started
    /// first (docs/apps/studio/design/guide.md).
    Guide,
    /// Every disc and folder of maps, what became of its levels, and the
    /// conversions (`games:Games`, and `imports:Imports` as it was;
    /// docs/apps/studio/design/games.md).
    Games,
    /// A character posed by hand (`pose:Pose`; docs/apps/studio/pose-studio.md).
    Pose,
    /// Acting it out in front of a camera, and a character that does it
    /// (`mocap:Mocap`; docs/apps/studio/mocap.md).
    Mocap,
    /// A short film: who is in it, what they say, the cameras and the video
    /// (`short-film:Film`; docs/apps/studio/short-film.md).
    ShortFilm,
    /// The Extract tool: tags out as standard files (`extract:Extract`;
    /// docs/apps/studio/extract.md).
    Extract,
    /// Films and screenshots (`films:`, `film:`, `shot:`).
    Films,
    /// The string tables (`text:Text`).
    Strings,
    /// The font editor (`font:Fonts`).
    Fonts,
    /// Cursor pictures, headset pointers and controller prompts (`tool:controls`).
    Controls,
    /// Make's makers (`tool:make`; docs/apps/studio/asset-makers.md).
    Make,
    /// Everything that was done (`tool:history`).
    History,
    /// The keyboard shortcuts (`tool:shortcuts`).
    Shortcuts,
    /// The New picture tool (`tool:new-asset`; docs/apps/studio/new-asset.md).
    NewPicture,
    /// Generate lightmaps: the bake queue's setup and progress (`tool:generate-lightmaps`).
    GenerateLightmaps,
    /// Bots and training (`tool:training`;
    /// docs/apps/studio/design/training.md).
    Training,
    /// What is the person's own to choose (`tool:settings`).
    Settings,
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
            ("disc", "getting-ready") => LinkPage::GettingReady,
            (crate::app::guide::KIND, _) => LinkPage::Guide,
            ("game", "vr") => LinkPage::Vr,
            ("game", "session") => LinkPage::Session,
            ("game", "rendering") => LinkPage::Rendering,
            ("game", "objects") => LinkPage::Objects,
            ("game", "profiler") => LinkPage::Profiler,
            ("devices", _) => LinkPage::Devices,
            // The conversions had a page of their own.
            ("games" | "imports", _) => LinkPage::Games,
            ("pose", _) => LinkPage::Pose,
            ("mocap", _) => LinkPage::Mocap,
            ("short-film", _) => LinkPage::ShortFilm,
            ("extract", _) => LinkPage::Extract,
            ("text", _) => LinkPage::Strings,
            ("font", _) => LinkPage::Fonts,
            ("tool", "controls") => LinkPage::Controls,
            ("tool", "make") => LinkPage::Make,
            ("tool", "history" | "git" | "review") => LinkPage::History,
            ("tool", "shortcuts") => LinkPage::Shortcuts,
            ("tool", "new-asset") => LinkPage::NewPicture,
            ("tool", "generate-lightmaps") => LinkPage::GenerateLightmaps,
            ("tool", "training") => LinkPage::Training,
            ("tool", "settings") => LinkPage::Settings,
            ("tool", "kit") => LinkPage::Kit,
            (k, _) if is_film_kind(k) => LinkPage::Films,
            _ => return None,
        })
    }

    /// The address it opens on the first time.
    pub fn address(self) -> Address {
        let other = |kind: &str, rest: &str| Address::Other { kind: kind.into(), rest: rest.into() };
        match self {
            LinkPage::Home => other("home", "Home"),
            LinkPage::GettingReady => other("disc", "getting-ready"),
            LinkPage::Guide => other(crate::app::guide::KIND, crate::app::guide::START),
            LinkPage::Vr => other("game", "vr"),
            LinkPage::Session => other("game", "session"),
            LinkPage::Rendering => other("game", "rendering"),
            LinkPage::Objects => other("game", "objects"),
            LinkPage::Profiler => other("game", "profiler"),
            LinkPage::Devices => other("devices", "builds"),
            LinkPage::Games => other("games", "Games"),
            LinkPage::Pose => other("pose", "Pose"),
            LinkPage::Mocap => other("mocap", "Mocap"),
            LinkPage::ShortFilm => other("short-film", "Film"),
            LinkPage::Extract => other("extract", "Extract"),
            LinkPage::Films => other(LIBRARY, LIBRARY_REST),
            LinkPage::Strings => other("text", "Text"),
            LinkPage::Fonts => other("font", "Fonts"),
            LinkPage::Controls => other("tool", "controls"),
            LinkPage::Make => other("tool", "make"),
            LinkPage::History => other("tool", "history"),
            LinkPage::Shortcuts => other("tool", "shortcuts"),
            LinkPage::NewPicture => other("tool", "new-asset"),
            LinkPage::GenerateLightmaps => other("tool", "generate-lightmaps"),
            LinkPage::Training => other("tool", "training"),
            LinkPage::Settings => other("tool", "settings"),
            LinkPage::Kit => other("tool", "kit"),
        }
    }

    pub const ALL: [LinkPage; 26] = [
        LinkPage::Home,
        LinkPage::GettingReady,
        LinkPage::Guide,
        LinkPage::Vr,
        LinkPage::Session,
        LinkPage::Rendering,
        LinkPage::Objects,
        LinkPage::Profiler,
        LinkPage::Devices,
        LinkPage::Games,
        LinkPage::Pose,
        LinkPage::Mocap,
        LinkPage::ShortFilm,
        LinkPage::Extract,
        LinkPage::Films,
        LinkPage::Strings,
        LinkPage::Fonts,
        LinkPage::Controls,
        LinkPage::Make,
        LinkPage::History,
        LinkPage::Shortcuts,
        LinkPage::NewPicture,
        LinkPage::GenerateLightmaps,
        LinkPage::Training,
        LinkPage::Settings,
        LinkPage::Kit,
    ];

    /// Whether this page starts with the Library beside it: the tools that
    /// open and edit tags. Every other link page has it only while it is
    /// asked for (`App::show_library`).
    pub fn library_beside(self) -> bool {
        matches!(self, LinkPage::Make | LinkPage::NewPicture | LinkPage::Strings)
    }

    /// Whether it is a part of the running game's one screen: these pages
    /// share a tab, and the page says which part is in front.
    pub fn of_the_game(self) -> bool {
        matches!(self, LinkPage::Session | LinkPage::Rendering | LinkPage::Objects)
    }

    /// Its key in `shell.tabs` and [`App::open_page`].
    pub fn key(self) -> &'static str {
        match self {
            LinkPage::Home => "home",
            LinkPage::GettingReady => "getting-ready",
            LinkPage::Guide => "guide",
            LinkPage::Vr => "vr",
            LinkPage::Session => "session",
            LinkPage::Rendering => "rendering",
            LinkPage::Objects => "objects",
            LinkPage::Profiler => "profiler",
            LinkPage::Devices => "devices",
            LinkPage::Games => "games",
            LinkPage::Pose => "pose",
            LinkPage::Mocap => "mocap",
            LinkPage::ShortFilm => "short-film",
            LinkPage::Extract => "extract",
            LinkPage::Films => "films",
            LinkPage::Strings => "strings",
            LinkPage::Fonts => "fonts",
            LinkPage::Controls => "controls",
            LinkPage::Make => "make",
            LinkPage::History => "history",
            LinkPage::Shortcuts => "shortcuts",
            LinkPage::NewPicture => "new-asset",
            LinkPage::GenerateLightmaps => "generate-lightmaps",
            LinkPage::Training => "training",
            LinkPage::Settings => "settings",
            LinkPage::Kit => "kit",
        }
    }

    pub fn from_key(key: &str) -> Option<LinkPage> {
        // The conversions had a page of their own.
        let key = match key {
            "imports" => LinkPage::Games.key(),
            "git" => LinkPage::History.key(),
            _ => key,
        };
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
            LinkPage::GettingReady => "Getting ready",
            LinkPage::Guide => "Guide",
            LinkPage::Vr => "VR",
            LinkPage::Session | LinkPage::Rendering | LinkPage::Objects => "Running game",
            LinkPage::Profiler => "Profiler",
            LinkPage::Devices => "Devices",
            LinkPage::Games => "Games",
            LinkPage::Pose => "Pose",
            LinkPage::Mocap => "Motion capture",
            LinkPage::ShortFilm => "New short film",
            LinkPage::Extract => "Extract",
            LinkPage::Films => "Captures",
            LinkPage::Strings => "Strings",
            LinkPage::Fonts => "Fonts",
            LinkPage::Controls => "Cursors and buttons",
            LinkPage::Make => "Make",
            LinkPage::History => "History",
            LinkPage::Shortcuts => "Keyboard shortcuts",
            LinkPage::NewPicture => "New picture",
            LinkPage::GenerateLightmaps => "Lightmaps",
            LinkPage::Training => "Bots and training",
            LinkPage::Settings => "Settings",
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
