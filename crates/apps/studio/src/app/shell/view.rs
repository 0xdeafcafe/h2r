//! One description of the frame (docs/apps/studio/frame.md, "Pages and
//! focus"): the page in front, the pages the strip offers, and the body the
//! front page draws, all read from the app's state. `ui::frame` draws the
//! body this names and `ui::shell::doc_tabs` lights the page this names, so
//! the strip, the body and `shell.tabs` (under `frame`) say the same.
//! Each frame still records the body it drew ([`Frame::body_drawn`]) and
//! keeps any disagreement ([`App::check_body`]).
//!
//! [`Frame::body_drawn`]: crate::app::frame::Frame::body_drawn

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::{Doc, NO_PLAYLIST_FILE, Surface};
use crate::app::frame::brought_by;
use crate::app::frame::{self, Link};
use crate::app::graph::Address;
use crate::app::level_tab::LevelTab;
use crate::app::panes::{LIBRARY, Place};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, ToolKind};

pub use super::page::{Dest, LinkPage, Page};

impl App {
    pub(crate) fn open_string_labels(&mut self) -> Action {
        self.map_text.front = true;
        Action::OpenPage("strings".into())
    }
}

/// How many disagreements [`BodyCheck`] keeps.
const KEPT: usize = 32;

impl LinkPage {
    /// The body it draws: the Engine pages, Devices, Games, Pose and
    /// Extract draw their own page ([`Body::Page`]); the others draw their link on the
    /// full-width Bench. None draws in the dock, whose Bench can be hidden.
    pub fn body(self) -> Body {
        match self {
            LinkPage::Home
            | LinkPage::GettingReady
            | LinkPage::Guide
            | LinkPage::Session
            | LinkPage::Rendering
            | LinkPage::Objects
            | LinkPage::Profiler
            | LinkPage::Vr
            | LinkPage::Devices
            | LinkPage::Games
            | LinkPage::Pose
            | LinkPage::Mocap
            | LinkPage::ShortFilm
            | LinkPage::Films

            | LinkPage::Extract => {
                Body::Page(self)
            }
            // A tool is a page of its own (docs/apps/studio/frame.md, "Tool pages").
            LinkPage::Make
            | LinkPage::History

            | LinkPage::Shortcuts
            | LinkPage::NewPicture
            | LinkPage::GenerateLightmaps
            | LinkPage::Training
            | LinkPage::LevelChecks
            | LinkPage::Settings
            | LinkPage::Kit => Body::Page(self),
            LinkPage::Strings | LinkPage::Fonts | LinkPage::Controls => Body::Page(self),
        }
    }
}

/// What the window draws under the bar, named as
/// [`Frame::body_drawn`](crate::app::frame::Frame::body_drawn) names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    Scripts,
    Cinematics,
    Sky,
    /// A full-width editor with no dock.
    Bench,
    /// The dock: World, the Tags home and the Bench beside them.
    Dock,
    /// A link page's own full-width page, with no Bench head
    /// (`page:<key>`).
    Page(LinkPage),
}

impl Body {
    pub fn id(self) -> &'static str {
        match self {
            Body::Scripts => "scripts",
            Body::Cinematics => "cinematics",
            Body::Sky => "sky",
            Body::Bench => "bench",
            Body::Dock => "dock",
            Body::Page(LinkPage::Home) => "page:home",
            Body::Page(LinkPage::GettingReady) => "page:getting-ready",
            Body::Page(LinkPage::Guide) => "page:guide",
            Body::Page(LinkPage::Session) => "page:session",
            Body::Page(LinkPage::Rendering) => "page:rendering",
            Body::Page(LinkPage::Objects) => "page:objects",
            Body::Page(LinkPage::Profiler) => "page:profiler",
            Body::Page(LinkPage::Vr) => "page:vr",
            Body::Page(LinkPage::Devices) => "page:devices",
            Body::Page(LinkPage::Games) => "page:games",
            Body::Page(LinkPage::Make) => "page:make",
            Body::Page(LinkPage::History) => "page:history",
            Body::Page(LinkPage::Shortcuts) => "page:shortcuts",
            Body::Page(LinkPage::Training) => "page:training",
            Body::Page(LinkPage::LevelChecks) => "page:level-checks",
            Body::Page(LinkPage::Settings) => "page:settings",
            Body::Page(LinkPage::Kit) => "page:kit",
            Body::Page(LinkPage::Strings) => "page:strings",
            Body::Page(LinkPage::Controls) => "page:controls",
            Body::Page(LinkPage::NewPicture) => "page:new-asset",
            Body::Page(LinkPage::GenerateLightmaps) => "page:generate-lightmaps",
            Body::Page(LinkPage::Pose) => "page:pose",
            Body::Page(LinkPage::Mocap) => "page:mocap",
            Body::Page(LinkPage::ShortFilm) => "page:short-film",
            Body::Page(LinkPage::Extract) => "page:extract",
            Body::Page(_) => "page",
        }
    }
}

/// A frame whose drawn body is not the one its front page draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// Its number among every mismatch since the start, from 1.
    pub n: u64,
    /// The front page's key ([`App::page_key`]).
    pub page: String,
    pub expected: Body,
    pub drawn: &'static str,
}

/// The last check and the disagreements found ([`App::check_body`]).
#[derive(Clone, Debug, Default)]
pub struct BodyCheck {
    /// The front page, the body it draws and the body drawn, as last
    /// checked: a mismatch is kept once when it starts, not every frame.
    last: Option<(Page, Body, &'static str)>,
    /// The newest mismatches, oldest first, at most [`KEPT`].
    kept: VecDeque<Mismatch>,
    /// Every mismatch since the start.
    count: u64,
}

impl BodyCheck {
    /// The mismatches kept, oldest first.
    pub fn kept(&self) -> impl Iterator<Item = &Mismatch> {
        self.kept.iter()
    }
    /// Every mismatch since the start.
    pub fn count(&self) -> u64 {
        self.count
    }
}

/// A surface whose tool's editor has the whole width when its document has
/// no link of its own on the chain.
fn wide_surface(surface: Surface) -> bool {
    matches!(
        surface,
        Surface::Playlists | Surface::UiScreens | Surface::Hud | Surface::Package
    )
}

/// The single-instance tabs `key` names: their tab opens with nothing in
/// it when their editor holds nothing, and stays until it is closed.
pub fn single_doc(key: &str) -> Option<Doc> {
    Some(match key {
        "ui" => Doc::Ui,
        "hud" => Doc::Hud,
        "playlists" => Doc::Playlists,
        "rules" => Doc::Rules,
        "skulls" => Doc::Skulls,
        "campaigns" => Doc::Campaigns,
        crate::app::game_setup::game_content::KIND => Doc::GameContent,
        _ => return None,
    })
}

pub const LEVEL_PAGES: &[(&str, Page)] = &[
    ("scripts", Page::Scripts),
    ("cinematics", Page::Cinematics),
    ("sky", Page::Sky),
];

/// Other fixed shell destinations besides link pages and document tools.
pub const SHELL_PAGE_KEYS: &[&str] = &["tags", "world", "textures", "packages", "changes", "patches", "review"];

/// The level page `key` names (`scripts`, `cinematics`, or one bound to a
/// map, `scripts:<map>`), with that map.
pub fn level_page(key: &str) -> Option<(Page, Option<&str>)> {
    let (word, map) = match key.split_once(':') {
        Some((word, map)) if !map.is_empty() => (word, Some(map)),
        Some(_) => return None,
        None => (key, None),
    };
    let (_, page) = LEVEL_PAGES.iter().find(|(key, _)| *key == word)?;
    Some((*page, map))
}

/// An item id `key` is ([`App::open_page`]): its kind and the rest.
pub fn item_key(key: &str) -> Option<(&str, &str)> {
    let (kind, rest) = key.split_once(':')?;
    let known = matches!(kind, "tag" | "package" | "item" | "voice" | "forge" | "clip" | "asset")
        || kind == crate::app::films::FILM
        || kind == crate::app::films::SHOT;
    (known && !rest.is_empty()).then_some((kind, rest))
}

/// The page a tool's document is on: the level's tools are World's, and a
/// picture that is chosen has its own ([`App::go`]).
pub fn tool_key(tool: ToolKind) -> &'static str {
    match tool {
        ToolKind::Scenario | ToolKind::Tags | ToolKind::Textures => "world",
        ToolKind::Scripts => "scripts",
        ToolKind::Playlists => "playlists",
        ToolKind::UiScreens => "ui",
        ToolKind::Hud => "hud",
        ToolKind::Package => "packages",
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A tab's stable key: the same for the tab's whole life, whatever its
    /// document shows. The map's tab is `world`; a tool's document its
    /// tool id (`playlists`, `game-setup`); a tag
    /// `tag:<map>:<group>:<path>` with the map it was opened on; a package
    /// item shown from its source `source:<item id>`, so two packages'
    /// items of one name are two keys.
    pub fn doc_key(&self, doc: Doc) -> String {
        match doc {
            Doc::Map => "world".to_owned(),
            Doc::Tag(id) => {
                let map = self
                    .tabs
                    .list()
                    .iter()
                    .find(|t| t.doc == doc)
                    .and_then(|t| t.map.as_deref())
                    .unwrap_or("-");
                match self.tags.tag(id) {
                    Some(t) => format!("tag:{map}:{}:{}", ::tags::defs::fourcc_text(t.group), t.name),
                    None => format!("tag:{map}:{:#010x}", id.0),
                }
            }
            Doc::SourceAsset(_) => match self.source_asset(doc) {
                Some(source) => format!("source:{}", source.id),
                None => "source:closed".to_owned(),
            },
            Doc::Material(id) => format!("material:{id}"),
            Doc::Sound(id) => format!("mix:{id}"),
            Doc::Asset(_) => self.doc_id(doc),
            // The game type page is one tab, keyed by the game type it is on.
            Doc::Rules => match self.game_type_key() {
                Some(key) => format!("{}:{key}", crate::app::game_setup::game_type::KIND),
                None => "rules".to_owned(),
            },
            other => other.tool_id().expect("a tool document").to_owned(),
        }
    }

    /// A page's key, as `shell.tabs` answers it under `frame`. The level's
    /// Scripts and Cinematics are its own, `scripts:<map>` and
    /// `cinematics:<map>`: a key kept across a scenario replacement opens
    /// nothing on the next one.
    pub fn page_key(&self, page: Page) -> String {
        let level = |word: &str| match self.loaded_map() {
            Some(map) => format!("{word}:{map}"),
            None => word.to_owned(),
        };
        match page {
            Page::World => "world".to_owned(),
            Page::Tag => "tag".to_owned(),
            Page::Scripts => level("scripts"),
            Page::Cinematics => level("cinematics"),
            Page::Sky => level("sky"),
            Page::Link(link) => link.key().to_owned(),
            Page::Doc(doc) => self.doc_key(doc),
        }
    }

    /// A page's name in the strip.
    pub fn page_title(&self, page: Page) -> String {
        match page {
            Page::World => "World".to_owned(),
            Page::Tag => self.frame.chain.current().map_or_else(|| "Tag".to_owned(), |l| frame::short_name(&l.address)),
            Page::Scripts => "Scripts".to_owned(),
            Page::Cinematics => "Cinematics".to_owned(),
            // Beside the level's own tab, so it says whose sky it is.
            Page::Sky if self.tabs.has(Doc::Map) => format!("{} sky", self.doc_title(Doc::Map)),
            Page::Sky => "Sky".to_owned(),
            Page::Link(LinkPage::Guide) => crate::app::guide::title(self.guide_page()).to_owned(),
            // The tab beside Home says how far it is.
            Page::Link(LinkPage::GettingReady) => match self.reading().and_then(|r| r.percent()) {
                Some(percent) => format!("{} {percent}%", LinkPage::GettingReady.title()),
                None => LinkPage::GettingReady.title().to_owned(),
            },
            #[cfg(feature = "native")]
            Page::Link(LinkPage::ShortFilm) => self.film.title(),
            Page::Link(LinkPage::Films) => self.film_tab_title().unwrap_or_else(|| LinkPage::Films.title().to_owned()),
            Page::Link(LinkPage::Make) if self.maker.ui.route == crate::asset_maker::Route::References => {
                let Some(draft) = &self.maker.ui.picture else { return LinkPage::Make.title().to_owned() };
                let name = draft.original.as_ref().map_or("Picture AI", |r| r.name.rsplit('\\').next().unwrap_or(&r.name));
                if draft.ready { format!("{name} •") } else { name.to_owned() }
            }
            Page::Link(link) => link.title().to_owned(),
            Page::Doc(doc) => self.doc_title(doc),
        }
    }

    /// A named film stays named when its Captures tab is behind another page.
    fn film_tab_title(&self) -> Option<String> {
        let page = LinkPage::Films;
        let link = self.frame.chain.current()
            .filter(|link| LinkPage::of(&link.address) == Some(page))
            .or_else(|| self.tabs.links.iter().find_map(|(kept, link)| (*kept == page).then_some(link)))?;
        let Address::Other { kind, rest } = &link.address else { return None };
        if kind != crate::app::films::FILM {
            return None;
        }
        let path = std::path::Path::new(rest);
        let film = self.films.film(path)
            .or_else(|| self.films.player.film.as_ref().filter(|film| film.path == path));
        if let Some(film) = film.filter(|film| film.problem.is_none()) {
            return Some(self.capture_film_title(film));
        }
        // A film outside the library can be opened without playing it.
        path.file_stem().map(|name| name.to_string_lossy().into_owned())
    }

    /// The page in front, in this order: the link page whose link the chain
    /// is on (Home and Games among them); a library tag the chain is
    /// on with no level and no tab open to hold it (Tag); else the front
    /// tab's page, the map's being World, or the level's Scripts or
    /// Cinematics when its tools are in front on that tab. Nothing open is
    /// Home, or the empty window once Home is closed.
    pub fn front_page(&self) -> Page {
        let link = self.frame.chain.current();
        if let Some(page) = link.and_then(|l| LinkPage::of(&l.address)) {
            return Page::Link(page);
        }
        if link.is_some_and(|l| matches!(l.address, Address::Tag { .. }))
            && self.tabs.front.is_none()
            && !self.tabs.has(Doc::Map)
        {
            return Page::Tag;
        }
        match self.tabs.front {
            None if !self.tabs.has(Doc::Map) => Page::Link(LinkPage::Home),
            None | Some(Doc::Map) => self.level_page().unwrap_or(Page::World),
            Some(doc) => Page::Doc(doc),
        }
    }

    /// The level has Scripts and Cinematics: a Halo 2 level is open in the
    /// map's tab.
    pub(crate) fn level_tools(&self) -> bool {
        self.tabs.has(Doc::Map) && self.session.is_open() && self.loaded_halo1().is_none()
    }

    /// The level's own page in front of World: Scripts or Cinematics,
    /// while the level's tools are in front (Here, its scenario or one of
    /// its placements on the chain).
    fn level_page(&self) -> Option<Page> {
        if !self.level_tools() {
            return None;
        }
        let tools = match self.frame.chain.current() {
            None => true,
            Some(link) => match &link.address {
                Address::Tag { key, .. } => {
                    key.group.0 == *b"scnr" && !frame::TAG_TABS.contains(&link.lens.as_str())
                }
                Address::Other { kind, .. } => kind == "place",
                _ => false,
            },
        };
        match self.level_tab().filter(|_| tools)? {
            LevelTab::Scripts => Some(Page::Scripts),
            LevelTab::Cinematics => Some(Page::Cinematics),
            LevelTab::Sky => Some(Page::Sky),
            _ => None,
        }
    }

    /// The body a page draws: Home's page, the level's scripts or
    /// cinematics, a full-width editor (VR, the films, the packages, a
    /// tool's document whose tool has the width), else the dock.
    pub fn page_body(&self, page: Page) -> Body {
        match page {
            Page::Scripts => Body::Scripts,
            Page::Cinematics => Body::Cinematics,
            Page::Sky => Body::Sky,
            Page::World | Page::Tag => Body::Dock,
            Page::Link(link) => link.body(),
            Page::Doc(doc) => self.doc_body(doc),
        }
    }

    /// A document's body. The map and a tag draw in the dock. A tool's
    /// document draws in the dock when the link in front is its own (a
    /// HUD's or a screen's tag brought its tool); else full width for
    /// playlists, a script, game setup, a screen, a HUD and a package, and
    /// for a voice, a Forge variant or a package item only with no level
    /// open.
    fn doc_body(&self, doc: Doc) -> Body {
        if matches!(doc, Doc::Map | Doc::Tag(_))
            || self.frame.chain.current().is_some_and(|link| brought_by(link, doc))
        {
            return Body::Dock;
        }
        let wide = doc.holder().is_some_and(|tool| wide_surface(Surface::from(tool)));
        if wide || self.on_repository() { Body::Bench } else { Body::Dock }
    }

    /// Home has a tab: it opens with the window and stays until it is closed.
    pub(crate) fn home_open(&self) -> bool {
        let home = |address: &Address| LinkPage::of(address) == Some(LinkPage::Home);
        self.tabs.links.iter().any(|(page, _)| *page == LinkPage::Home) || self.frame.chain.current().is_some_and(|l| home(&l.address))
    }

    /// Home first while it is open, then World while a level is open with the
    /// pages of it that were opened, then the remaining link pages and
    /// document tabs.
    pub fn strip_pages(&self) -> Vec<Page> {
        let mut pages = Vec::new();
        pages.extend(self.home_open().then_some(Page::Link(LinkPage::Home)));
        if self.tabs.has(Doc::Map) {
            pages.push(Page::World);
        }
        if self.level_tools() {
            let key = self.level_tab_key();
            let open = self.tabs.level.iter().filter(|(level, _)| Some(level) == key.as_ref()).map(|(_, page)| *page);
            pages.extend(open);
            if let Some(front) = self.level_page().filter(|page| !pages.contains(page) && self.front_page() == *page) {
                pages.push(front);
            }
        }
        pages.extend(self.tabs.links.iter().filter(|(link, _)| *link != LinkPage::Home).map(|(link, _)| Page::Link(*link)));
        if let front @ Page::Link(_) = self.front_page()
            && front != Page::Link(LinkPage::Home)
            && !pages.contains(&front)
        {
            pages.push(front);
        }
        if self.front_page() == Page::Tag {
            pages.push(Page::Tag);
        }
        pages.extend(self.tabs.list().iter().filter(|t| t.doc != Doc::Map).map(|t| Page::Doc(t.doc)));
        super::page::arranged(pages, &self.tabs.order)
    }

    /// Put `page`'s tab in the gap `slot` of the strip, counted with the
    /// tab still where it is. Home and the level stay first.
    pub fn move_tab(&mut self, page: Page, slot: usize) {
        self.tabs.order = super::page::moved(self.strip_pages(), page, slot);
    }

    /// Keep the link pages in step with the chain: a link page's link in
    /// front (an old open action, a hop from a bench, `chain.*`) opens its
    /// page in the strip, and the page keeps the link it is on, so it comes
    /// back as it was left. Run after each action and before each frame
    /// reads its page.
    ///
    /// The level's Scripts or Cinematics in front joins the strip too, and
    /// stays until it is closed.
    pub fn sync_pages(&mut self) {
        if self.follow_package_link() {
            return;
        }
        let front = self.front_page();
        if matches!(front, Page::Scripts | Page::Cinematics | Page::Sky)
            && let Some(key) = self.level_tab_key()
            && !self.tabs.level.iter().any(|(level, page)| *level == key && *page == front)
        {
            self.tabs.level.push((key, front));
        }
        let Some(link) = self.frame.chain.current() else {
            return;
        };
        let Some(page) = LinkPage::of(&link.address) else {
            return;
        };
        let link = link.clone();
        // The running game's pages are one tab.
        match self.tabs.links.iter().position(|(p, _)| *p == page || (p.of_the_game() && page.of_the_game())) {
            Some(i) => self.tabs.links[i] = (page, link),
            None => self.tabs.links.push((page, link)),
        }
    }

    /// Bring the page `key` names to the front: the one resolver every
    /// menu row, strip click, deep link and `shell.open {page}` goes
    /// through ([`Action::OpenPage`], [`Self::go`]):
    ///
    /// - a link page, opened on the link it was left on, else its first;
    /// - `home`, `tags` (the Library, its search focused), `world`;
    /// - the level's `scripts` and `cinematics`, or `scripts:<map>` and
    ///   `cinematics:<map>`, refused when `<map>` is not the level open;
    /// - a single-instance tab, opened empty when nothing is in it
    ///   ([`single_doc`]): `ui`, `hud`, `playlists`, `rules`, `skulls`,
    ///   `campaigns`, `game-content`. `hud` is the open level's HUD, on its
    ///   tag's own tab, when the level has one ([`Self::open_hud`]);
    /// - an open tab by its key ([`Self::doc_key`]), or a tool document's
    ///   id that opens it;
    /// - an item by its id: a film (`film:<path>`, played as a double-click
    ///   plays it, asking before it replaces a session), a screenshot
    ///   (`shot:<path>`), a map variant (`forge:<map>:<file>`, in Forge's
    ///   document), a tag (`tag:<group>:<path>`, or a closed tab's
    ///   `tag:<map>:<group>:<path>`), a package, an item or a voice.
    ///
    /// A page already open comes forward: there is one of each. `Err`
    /// names a key no page has, or a page that cannot open now.
    pub fn open_page(&mut self, key: &str) -> Result<(), String> {
        if matches!(key, "packages" | "changes" | "patches") {
            self.open_working_package();
            return Ok(());
        }
        if key == "review" {
            self.open_review_history();
            return Ok(());
        }
        if let Some(id) = key.strip_prefix("pkg:") {
            return self.open_page(&format!("package:{id}"));
        }
        if let Some(page) = LinkPage::from_key(key) {
            if page == LinkPage::Home {
                self.dispatch(Action::ShowHome);
            } else {
                self.open_link_page(page);
            }
            return Ok(());
        }
        if let Some(address) = crate::app::guide::address(key) {
            return self.go(Dest::Hop { address, lens: "primary".to_owned() });
        }
        match key {
            "tags" => {
                self.show_library(None);
                return Ok(());
            }
            "tag" => return Err("open a tag from the Library: Tag is the page it shows".into()),
            "world" => return self.open_level_page(Page::World),
            "textures" => return self.open_textures(),
            _ => {}
        }
        if let Some((page, map)) = level_page(key) {
            if let Some(map) = map
                && self.loaded_map() != Some(map)
            {
                return Err(format!("{key} is {map}'s: open {map} first"));
            }
            return self.open_level_page(page);
        }
        if let Some(doc) = single_doc(key) {
            if doc == Doc::Hud {
                return self.open_hud();
            }
            self.open_single(doc);
            return Ok(());
        }
        // Game content showing the game types of one origin:
        // `game-content:package`.
        if let Some(word) = key.strip_prefix("game-content:") {
            use crate::app::game_setup::game_content::Origin;
            let origin = Origin::of(word).ok_or_else(|| format!("{key}: Game content has no game types from {word} (built-in, example or package)"))?;
            self.game_setup.objects.show = Some(false);
            self.game_setup.content_origin = Some(origin);
            self.open_single(Doc::GameContent);
            return Ok(());
        }
        if let Some(game_type) = key.strip_prefix("game-type:") {
            return self.open_game_type(game_type);
        }
        let open = self.tabs.list().iter().map(|t| t.doc).find(|&d| self.doc_key(d) == key);
        let tool = || super::TOOL_DOCS.into_iter().find(|d| d.tool_id() == Some(key));
        let Some(doc) = open.or_else(tool) else {
            return self.open_page_item(key);
        };
        let action = if self.tabs.has(doc) { Action::FocusDoc(doc) } else { Action::OpenDoc(doc) };
        self.dispatch(action);
        if !self.tabs.has(doc) {
            return Err(format!("{key} did not open"));
        }
        Ok(())
    }

    /// The level's pictures over the World, as its Structure > Textures row
    /// opens them. Those open already stay as they are.
    fn open_textures(&mut self) -> Result<(), String> {
        self.open_level_page(Page::World)?;
        if self.level_colours_open() && crate::ui::kit::colour::many::textures_open() {
            return Ok(());
        }
        self.level_textures()
    }

    /// Whether [`Self::open_page`] knows `key`: a fixed page, a link page,
    /// the level's pages, a single-instance tab, an open tab's key, a tool
    /// document's id or an item's id. A known key can still be refused
    /// (World with no level open, a tag the open level lacks).
    pub fn is_page_key(&self, key: &str) -> bool {
        LinkPage::from_key(key).is_some()
            || SHELL_PAGE_KEYS.contains(&key)
            || crate::app::guide::address(key).is_some()
            || key.starts_with("pkg:")
            || level_page(key).is_some()
            || single_doc(key).is_some()
            || self.tabs.list().iter().any(|t| self.doc_key(t.doc) == key)
            || super::TOOL_DOCS.into_iter().any(|d| d.tool_id() == Some(key))
            || item_key(key).is_some()
            || key.starts_with("game-content:")
            || key.starts_with("game-type:")
    }

    /// Opens the running game's edit queue.
    pub(crate) fn open_game_edits(&mut self) {
        self.open_tool_page(LinkPage::Session);
        self.frame.panes.edit("running").show("game-edits", crate::app::panes::Place::Below);
    }

    /// Go where a deep link points ([`Dest`]): every link of a Problems
    /// row, a review, a pick in the viewport, a reference in a tag or a
    /// row of a list resolves here and nowhere else, so the same asset
    /// opens the same tab from any of them. A route that edits the level
    /// brings World forward ([`Self::open_world`]).
    pub fn go(&mut self, dest: Dest) -> Result<(), String> {
        match dest {
            Dest::Key(key) => self.open_page(&key),
            Dest::Doc(doc) if self.tabs.has(doc) => {
                self.dispatch(Action::FocusDoc(doc));
                Ok(())
            }
            Dest::Doc(doc) => {
                self.dispatch(Action::OpenDoc(doc));
                if self.tabs.has(doc) { Ok(()) } else { Err(format!("{} did not open", self.doc_id(doc))) }
            }
            Dest::Field { asset, field } => {
                self.open_page(&asset)?;
                let text = asset.strip_prefix("tag:").unwrap_or(&asset);
                let tag = crate::app::tag_api::find_tag(&self.tags, text)
                    .ok_or_else(|| format!("no tag {text} in the open scenario"))?;
                self.navigate(crate::app::NavAction::Go { tag, path: Some(field), element: None })
            }
            Dest::Tool(ToolKind::Textures) if self.textures.selected.is_some() => {
                let tag = self.textures.selected.ok_or("No picture is chosen")?;
                self.go(Dest::Doc(Doc::Tag(tag)))
            }
            Dest::Tool(tool) => match tool_key(tool) {
                // A level tool: World in front on that tool (a pick in the
                // viewport brings the placement inspector up over Tags).
                "world" => {
                    self.open_world()?;
                    if self.tool != tool {
                        self.dispatch(Action::SetTool(tool));
                    }
                    Ok(())
                }
                key => self.open_page(key),
            },
            Dest::Level => self.open_world(),
            Dest::Hop { address, lens } => {
                self.hop_to(address, &lens);
                Ok(())
            }
        }
    }

    /// The document of the page in front: the tab it shows, the map for the
    /// level's World, Scripts and Cinematics, none for Home, Tags or a link
    /// page. Save and Undo resolve from it, never from a document hidden
    /// behind the page.
    pub fn visible_doc(&self) -> Option<Doc> {
        match self.front_page() {
            Page::Doc(doc) => Some(doc),
            Page::World | Page::Scripts | Page::Cinematics | Page::Sky => self.tabs.has(Doc::Map).then_some(Doc::Map),
            Page::Tag | Page::Link(_) => None,
        }
    }

    /// What Save (File > Save, Cmd+S) runs on the page in front, or why
    /// it is off: the visible document's save, the drafts of the map,
    /// language and package the Strings page lists (`Action::SaveStrings`;
    /// the page's **Save all** writes the others), the open font on the
    /// Fonts page (`Action::SaveFont`), the sets on Cursors and buttons,
    /// and nothing on a page that edits no document.
    pub fn save_action(&self) -> Result<Action, &'static str> {
        let listed = || self.string_drafts.listed.as_ref().is_some_and(|group| self.string_drafts.count(&group.filter()) > 0);
        match self.front_page() {
            page if self.of_menus(page) && self.menus.typed.dock_focus => {
                if listed() { Ok(Action::SaveStrings) } else { Err("No unsaved strings in this language and package") }
            }
            // A string table's tab lists the same strings.
            Page::Tag | Page::Doc(_) if self.strings_in_front() && listed() => Ok(Action::SaveStrings),
            Page::Link(LinkPage::Strings) if self.string_drafts.is_empty() => Err("Strings has no unsaved edits"),
            Page::Link(LinkPage::Strings) => match &self.string_drafts.listed {
                Some(group) if self.string_drafts.count(&group.filter()) > 0 => Ok(Action::SaveStrings),
                _ => Err("The strings shown have no unsaved edits: Save all on the page writes the others"),
            },
            // The open font.
            Page::Link(LinkPage::Fonts) => self.font_save_off().map_or(Ok(Action::SaveFont), Err),
            Page::Link(LinkPage::Pose) if self.pose_in_front() => Ok(Action::SavePose),
            #[cfg(feature = "native")]
            Page::Link(LinkPage::Mocap) => self.mocap_put_off().map_or(Ok(Action::SaveMocap), Err),
            #[cfg(feature = "native")]
            Page::Link(LinkPage::ShortFilm) => self.film_save_off().map_or(Ok(Action::SaveShortFilm), Err),
            Page::Cinematics if self.cinematics.shown_authored().is_some() => {
                Ok(Action::Cinematic(crate::app::CinematicAction::Save(None)))
            }
            Page::Link(LinkPage::Controls) if self.controls.dirty() => Ok(Action::SaveControls),
            Page::Link(LinkPage::Controls) => Err("No cursor or button sets have changed"),
            Page::Link(LinkPage::Vr) if self.vr_desk.dirty() => Ok(Action::SaveVr),
            Page::Link(LinkPage::Vr) => Err("Nothing on the VR page has changed since it was saved"),

            Page::Tag | Page::Link(_) => Err("The page in front has no document to save"),
            // The same reason File > Save playlist file gives.
            Page::Doc(Doc::Playlists) if !self.hoppers.is_open() => Err(NO_PLAYLIST_FILE),
            // Words that were typed over a menu or a HUD, and its own edits.
            page @ Page::Doc(_) if self.of_menus(page) && self.menus_unsaved_words() > 0 => Ok(Action::Menus(super::super::menus::MenusAction::Save)),
            Page::Doc(Doc::Hud) if crate::ui::sandbox::editing(self) => {
                if self.sandbox_design.unsaved().is_empty() { Err(crate::ui::sandbox::save_off(self)) } else { Ok(Action::SaveHudDesign) }
            }
            // Edited screens of ours with no checkout to save into.
            Page::Doc(Doc::Ui) if self.ui_save_off().is_some() => Err(self.ui_save_off().expect("checked")),
            _ => self
                .visible_doc()
                .and_then(|doc| self.doc_save_action(doc))
                .ok_or("The page in front has nothing to save"),
        }
    }

    /// [`Action::SaveStrings`]: write the drafts of the group the Strings
    /// page lists, and no other map's, language's or package's. A draft
    /// that does not write stays, and the Log says why.
    pub(crate) fn save_shown_strings(&mut self) {
        let Some(group) = self.string_drafts.listed.clone() else {
            self.info("Strings: no list is shown to save");
            return;
        };
        let n = self.string_drafts.count(&group.filter());
        let label = format!("{} · {} · {}", group.map, group.language, group.package);
        if n == 0 {
            self.info(format!("Strings: {label} has no unsaved edits"));
            return;
        }
        let params = json!({"map": group.map, "language": group.language, "package": group.package});
        match crate::api::Api::new().call(self, studio_proto::method::STRINGS_DRAFT_SAVE, params) {
            Ok(done) => match done["failed"].as_array().and_then(|f| f.first()) {
                Some(f) => self.error(format!(
                    "Strings: {label}: {} did not save: {}",
                    f["id"].as_str().unwrap_or("a string"),
                    f["error"].as_str().unwrap_or("it did not write")
                )),
                None => self.info(format!("Strings: saved {n} string{} of {label}", if n == 1 { "" } else { "s" })),
            },
            Err(why) => self.error(format!("Strings: {label} did not save: {}", why.message)),
        }
    }

    /// World in front for a route that edits the open level (a placement
    /// revealed, block-out, a level tool): World keeps the level's tool it
    /// was left on, and Scripts or Cinematics give way to it. With no level
    /// open the Library shows instead, on everything.
    pub fn open_world(&mut self) -> Result<(), String> {
        if self.tabs.has(Doc::Map) {
            self.open_level_page(Page::World)
        } else {
            self.show_library(Some(frame::LibraryScope::Everything));
            Ok(())
        }
    }

    /// One hop along the chain from the bench in front, the bench open on
    /// `lens` (a reference followed in a tag, a row of a tag list): Home
    /// gives way and a link page it lands on joins the strip.
    pub fn hop_to(&mut self, address: Address, lens: &str) {
        if self.open_package_link(&address, lens) {
            return;
        }
        self.leave_home();
        // A face, a pixel or an object of the running game is the
        // inspector's and has no page: the level is what it is seen in, not
        // a tag's tab, which cannot show it.
        let of_the_game = matches!(&address, Address::Other { kind, .. } if kind == "game");
        if of_the_game
            && LinkPage::of(&address).is_none()
            && self.tabs.has(Doc::Map)
            && matches!(self.front_page(), Page::Doc(doc) if doc != Doc::Map)
            && let Err(why) = self.open_level_page(Page::World)
        {
            self.error(why);
        }
        let scope = frame::scope_for(&self.frame.chain, self.loaded_map(), None);
        self.frame.chain.hop(Link { address, lens: lens.into(), selection: None, scope });
        self.sync_pages();
    }

    /// The next page of the strip in front (`forward`), else the one
    /// before, wrapping: the keyboard's way to every page, those the
    /// strip's width hides included.
    pub fn step_page(&mut self, forward: bool) -> Result<(), String> {
        let strip = self.menus_folded(self.strip_pages());
        if strip.is_empty() {
            return Err("no page is open".into());
        }
        let front = self.front_page();
        let at = strip.iter().position(|&p| p == front);
        let n = strip.len();
        let next = match (at, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        };
        let key = self.page_key(strip[next]);
        self.open_page(&key)
    }

    /// Close the page in front as the strip's **Close page** does: a
    /// document's tab (its editor asking about unsaved edits first), a link
    /// page or the level's Scripts and Cinematics. World stays.
    pub fn close_front_page(&mut self) -> Result<(), String> {
        match self.front_page() {
            Page::Doc(Doc::Map) | Page::World => Err("World is pinned: File > Close level closes it".into()),
            Page::Doc(doc) => {
                self.dispatch(Action::CloseDoc(doc));
                Ok(())
            }
            Page::Link(link) => {
                if !self.strip_pages().contains(&Page::Link(link)) {
                    return Err("Nothing is open".into());
                }
                self.close_link_page(link);
                Ok(())
            }
            Page::Tag => {
                self.frame.chain.restore(None);
                Ok(())
            }
            page @ (Page::Scripts | Page::Cinematics | Page::Sky) => {
                self.close_level_page(page);
                Ok(())
            }
        }
    }

    /// Take the open level's Scripts or Cinematics off the strip. In front,
    /// it gives way to the level.
    pub fn close_level_page(&mut self, page: Page) {
        let Some(key) = self.level_tab_key() else { return };
        self.tabs.level.retain(|(level, open)| *level != key || *open != page);
        let tab = match page {
            Page::Scripts => LevelTab::Scripts,
            Page::Cinematics => LevelTab::Cinematics,
            Page::Sky => LevelTab::Sky,
            _ => return,
        };
        if self.level_tab() == Some(tab) {
            self.frame.level_tabs.insert(key, LevelTab::Outliner);
        }
    }

    /// A single-instance tab to the front, open with nothing in it when
    /// its editor holds nothing ([`Tabs::hold`](super::Tabs::hold)); the
    /// script's tab is registered before the editor opens a starter or a
    /// file. Home, the Tags home and the link in front give way.
    pub(crate) fn open_single(&mut self, doc: Doc) {
        self.frame.peek = None;
        self.leave_home();
        match doc {
            Doc::Rules => self.rules.opened = true,
            Doc::GameContent => self.game_setup.hub = true,
            _ => self.tabs.hold(doc),
        }
        self.sync_tool_tabs(false);
        self.dispatch(Action::FocusDoc(doc));
    }

    /// The HUD page: the open level's HUD on its picture, in its tag's tab.
    /// A map the HUD tool has open for itself, or no HUD at all, has the
    /// page's own tab.
    fn open_hud(&mut self) -> Result<(), String> {
        let level = if self.hud.own().is_some() { None } else { self.hud_level() };
        let Some(name) = level else {
            self.open_single(Doc::Hud);
            return Ok(());
        };
        self.show_hud_tag(&name)
    }

    /// HUD `name` of the level that is open, on its picture.
    pub(crate) fn show_hud_tag(&mut self, name: &str) -> Result<(), String> {
        // The level's own, whatever other map was looked in.
        self.set_browse(None);
        self.open_page_item(&format!("tag:nhdt:{name}"))?;
        // Its picture, also for one last seen as fields.
        if self.flat_front().is_none()
            && let Some(at) = self.frame.chain.cursor
            && let Some(link) = self.frame.chain.links.get_mut(at)
            && matches!(&link.address, Address::Tag { key, .. } if key.path == name)
        {
            link.lens = "primary".to_owned();
        }
        Ok(())
    }

    /// The game type page on `game_type` (`game-type:<key>`, a starter's
    /// label or a script item's asset id): the one game type tab. Another
    /// game type replaces the open script through the editor's one dirty
    /// check ([`App::rules_replace`]): with unsaved edits it waits on Save,
    /// Discard or Cancel and the tab stays on the open one.
    fn open_game_type(&mut self, game_type: &str) -> Result<(), String> {
        if self.game_type_key().as_deref() != Some(game_type) {
            let file = if game_type.starts_with("item:") {
                let rows = self.game_content_rows();
                let row = rows.iter().find(|r| r.id == game_type);
                Some(row.and_then(|r| r.path.clone()).ok_or_else(|| format!("no game type {game_type}"))?)
            } else {
                None
            };
            let lens = self.game_setup.game_type.lens;
            self.game_type_open(game_type, file.as_deref(), lens, false)?;
        }
        self.open_single(Doc::Rules);
        Ok(())
    }

    /// An item by its id ([`item_key`]): a capture on the Captures page, a
    /// map variant, a tag, a package, an item or a voice in its document.
    fn open_page_item(&mut self, key: &str) -> Result<(), String> {
        let no_page = || format!("no page is {key}: shell.tabs lists the keys under frame.strip");
        let (kind, rest) = item_key(key).ok_or_else(no_page)?;
        self.leave_home();
        match kind {
            super::super::asset_docs::KEY => {
                self.asset_open_key(rest)?;
            }
            crate::app::films::FILM => self.open_film(std::path::Path::new(rest)),
            crate::app::films::SHOT => self.open_shot(std::path::Path::new(rest)),
            "clip" => {
                let row = self
                    .films
                    .clips
                    .iter()
                    .find(|c| c.matches_id(key))
                    .cloned()
                    .ok_or_else(|| format!("no clip {key}: films.clips.list lists them"))?;
                self.open_clip(&row)?;
            }
            _ => {
                let logged = self.log.mark();
                match crate::app::assets::AssetId::parse(key) {
                    Ok(_) => self.open_asset(key, None),
                    // A tag tab's key names the map it was opened on.
                    Err(why) => {
                        let (map, tag) = rest.split_once(':').filter(|_| kind == "tag").ok_or(why)?;
                        if self.loaded_map() != Some(map) {
                            return Err(format!("{key} is {map}'s: open {map} first"));
                        }
                        let asset = format!("tag:{tag}");
                        crate::app::assets::AssetId::parse(&asset)?;
                        self.open_asset(&asset, None);
                    }
                }
                // The opener says why it refused in the log, as an action does.
                if self.log.mark() > logged
                    && let Some(line) = self.log.lines().last()
                    && let editor_core::Status::Error(why) = &line.status
                {
                    return Err(why.clone());
                }
            }
        }
        self.sync_pages();
        Ok(())
    }

    /// Whether the Library shows beside the page in front, or will at the
    /// next draw.
    pub fn library_open(&self) -> bool {
        let library = &self.frame.library;
        library.focus || self.frame.panes.layout(self.frame.panes.key()).shows(LIBRARY, Place::Left)
    }

    /// The Library opened beside the page in front, the keyboard left where
    /// it is.
    pub fn open_library(&mut self) {
        let key = self.frame.panes.key();
        let place = self.frame.panes.layout(key).place(LIBRARY, Place::Left);
        self.frame.panes.show(key, LIBRARY, place);
    }

    /// How wide the place the Library is at was made (how tall, at the
    /// foot); `None` is its usual size.
    pub fn library_width(&self) -> Option<f32> {
        let key = self.frame.panes.key();
        let layout = self.frame.panes.layout(key);
        let place = layout.place(LIBRARY, Place::Left);
        let kept = self.frame.panes.pane_size(key, LIBRARY, place);
        kept.unwrap_or_else(|| match place {
            Place::Foot => self.frame.widths.drawer,
            place => layout.sizes.get(&place).copied(),
        })
    }

    pub fn set_library_width(&mut self, to: Option<f32>) {
        let layout = self.frame.panes.edit(self.frame.panes.key());
        match layout.place(LIBRARY, Place::Left) {
            Place::Foot => {
                self.frame.panes.clear_foot_sizes();
                self.frame.widths.drawer = to;
            }
            place => layout.resize(place, to),
        }
    }

    /// The Library put away to the window's edge, with what shares its place.
    pub fn close_library(&mut self) {
        (self.frame.library.focus, self.frame.library.inside) = (false, false);
        let key = self.frame.panes.key();
        let place = self.frame.panes.layout(key).place(LIBRARY, Place::Left);
        self.frame.panes.put_away(key, place);
    }

    /// The Library shown and its search focused (Tag > Library, Cmd+L,
    /// `shell.open {page: "tags"}`), on whatever page is in front at the
    /// next draw. `scope` sets what it lists; This level needs a level open.
    pub fn show_library(&mut self, scope: Option<frame::LibraryScope>) {
        self.frame.library.focus = true;
        if let Some(scope) = scope {
            self.set_library_scope(scope);
        }
    }

    /// Cmd+L: closed, it shows and takes the search; shown with the
    /// keyboard elsewhere, it takes the search. Pressing it again gives
    /// the page its keys back without changing the layout.
    pub fn library_key(&mut self) {
        if self.frame.library.inside {
            self.frame.library.inside = false;
            self.frame.library.focus = false;
        } else {
            self.show_library(None);
        }
    }

    /// With no open level, its scope shows Everything without overwriting
    /// the scope that will be used when the level opens.
    pub fn library_scope(&self) -> frame::LibraryScope {
        match self.frame.library.scope {
            frame::LibraryScope::Scenario if !self.session.is_open() => frame::LibraryScope::Everything,
            scope => scope,
        }
    }

    /// What the Library lists. The level's tags need a level open.
    pub fn set_library_scope(&mut self, scope: frame::LibraryScope) {
        let level = self.session.is_open();
        self.frame.library.scope = match scope {
            frame::LibraryScope::Scenario if !level => frame::LibraryScope::Everything,
            other => other,
        };
    }

    /// World, Scripts or Cinematics in front: the open level's pages.
    /// World keeps the level's tool it was left on, unless that is Scripts
    /// or Cinematics, which are pages of their own.
    fn open_level_page(&mut self, page: Page) -> Result<(), String> {
        let word = self.page_title(page).to_lowercase();
        if !self.tabs.has(Doc::Map) {
            return Err(format!("{word} is the open level's: open a level first"));
        }
        if page != Page::World && !self.level_tools() {
            return Err(format!("{word} is a Halo 2 level's: open one first"));
        }
        let tab = match (page, self.level_tab().unwrap_or_default()) {
            (Page::Scripts, _) => LevelTab::Scripts,
            (Page::Cinematics, _) => LevelTab::Cinematics,
            (Page::Sky, _) => LevelTab::Sky,
            // The Skybox is opened with the Sky tool in hand, which the World
            // has again after it.
            (_, LevelTab::Sky) if self.world_tool() == WorldTool::Sky => LevelTab::Environment,
            (_, LevelTab::Scripts | LevelTab::Cinematics | LevelTab::Sky) => LevelTab::Outliner,
            (_, kept) => kept,
        };
        self.leave_home();
        if !self.choose_level_tab(tab) {
            self.dispatch(Action::FocusDoc(Doc::Map));
        }
        Ok(())
    }

    /// A link page to the front, as the old open actions did: Home and the
    /// Tags home give way and the chain is that one link.
    pub(crate) fn open_link_page(&mut self, page: LinkPage) {
        self.sync_tabs();
        self.frame.peek = None;
        self.leave_home();
        let kept = self.tabs.links.iter().find(|(p, _)| *p == page).map(|(_, l)| l.clone());
        match kept {
            Some(link) => {
                self.frame.chain.open(link);
            }
            // The films' first open reads the folder too.
            None if page == LinkPage::Films => self.open_films(),
            None => {
                let address = page.address();
                self.frame.chain.open(Link {
                    address,
                    lens: "primary".into(),
                    selection: None,
                    scope: frame::Scope::Everywhere,
                });
            }
        }
        // The document and level selection behind it came first, even
        // when they have yet to be drawn.
        self.frame.front_seen = self.front_doc();
        self.frame.selection_seen = match self.session.selection().as_slice() {
            [one] => Some(*one),
            _ => None,
        };
        self.sync_pages();
    }

    /// A tab for `page` behind what is in front.
    pub(in crate::app) fn add_link_page(&mut self, page: LinkPage) {
        if !self.tabs.links.iter().any(|(p, _)| *p == page) {
            let link = Link { address: page.address(), lens: "primary".into(), selection: None, scope: frame::Scope::Everywhere };
            self.tabs.links.push((page, link));
        }
    }

    /// Closing a link page reveals the front document, then the newest
    /// remaining link page, then Home if it is open. With none left the
    /// window is empty (`ui::shell::empty`).
    pub fn close_link_page(&mut self, page: LinkPage) {
        self.tabs.links.retain(|(p, _)| *p != page);
        let front = self.frame.chain.current().is_some_and(|l| LinkPage::of(&l.address) == Some(page));
        if front {
            self.frame.chain.restore(None);
            let next = self.tabs.links.iter().rev().find(|(p, _)| *p != LinkPage::Home).map(|(p, _)| p.key());
            match (self.tabs.front(), next) {
                (Some(doc), _) => self.focus_document_bench(doc),
                (None, Some(key)) => {
                    let _ = self.open_page(key);
                }
                // Home, open behind it or not, is the page with nothing else.
                (None, None) => {}
            }
        }
    }

    /// Compare the body this frame drew with the one `page` draws
    /// ([`Self::page_body`], read before the frame drew). A mismatch is
    /// logged and kept once when it starts; a frame with nothing drawn yet
    /// is not checked.
    pub fn check_body(&mut self, page: Page, expected: Body) {
        let Some(drawn) = self.frame.body_drawn else {
            return;
        };
        let now = (page, expected, drawn);
        if self.tabs.check.last == Some(now) {
            return;
        }
        self.tabs.check.last = Some(now);
        if expected.id() == drawn {
            return;
        }
        let key = self.page_key(page);
        eprintln!("studio: frame: page {key} should draw {} but drew {drawn}", expected.id());
        let check = &mut self.tabs.check;
        check.count += 1;
        if check.kept.len() == KEPT {
            check.kept.pop_front();
        }
        check.kept.push_back(Mismatch { n: check.count, page: key, expected, drawn });
    }

    /// The frame's description as `shell.tabs` answers it under `frame`:
    /// the front page's key, the body it draws, the body the last frame
    /// drew and whether they agree, the strip, the focus history (least
    /// recent first) and the mismatches kept. A pure read.
    pub fn frame_view(&self) -> Value {
        let front = self.front_page();
        let body = self.page_body(front);
        let strip: Vec<Value> = self
            .strip_pages()
            .into_iter()
            .map(|page| {
                let mut v = json!({
                    "key": self.page_key(page),
                    "title": self.page_title(page),
                    "pinned": page == Page::World,
                    "front": page == front,
                });
                // Editors with their own history while their page is in front.
                if page == Page::Link(LinkPage::Controls) {
                    v["dirty"] = self.controls.dirty().into();
                    v["can_undo"] = self.controls.can_undo(false).into();
                    v["can_redo"] = self.controls.can_undo(true).into();
                }
                if page == Page::Cinematics {
                    let (undo, redo) = self.cinematic_can();
                    v["can_undo"] = undo.into();
                    v["can_redo"] = redo.into();
                }
                v
            })
            .collect();
        let history: Vec<String> = self.tabs.history().iter().map(|&d| self.doc_key(d)).collect();
        let check = &self.tabs.check;
        let kept: Vec<Value> = check
            .kept()
            .map(|m| json!({"n": m.n, "page": m.page, "expected": m.expected.id(), "drawn": m.drawn}))
            .collect();
        json!({
            "front": self.page_key(front),
            "body": body.id(),
            "drawn": self.frame.body_drawn,
            "agrees": self.frame.body_drawn.map(|drawn| drawn == body.id()),
            "strip": strip,
            "split": self.split().map(|s| json!({"page": self.page_key(s.page), "side": s.side.id(), "share": s.share, "why": s.why})),
            "history": history,
            "mismatches": {"count": check.count(), "kept": kept},
        })
    }
}
