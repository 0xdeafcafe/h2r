//! One description of the frame (docs/apps/studio/frame.md, "Pages and
//! focus"): the page in front, the pages the strip offers, and the body the
//! front page draws, all read from the app's state. `ui::frame` draws the
//! body this names and `ui::document_tabs` lights the page this names, so
//! the strip, the body and `shell.tabs` (under `frame`) say the same.
//! Each frame still records the body it drew ([`Frame::body_drawn`]) and
//! keeps any disagreement ([`App::check_body`]).
//!
//! [`Frame::body_drawn`]: crate::app::frame::Frame::body_drawn

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::{Doc, Surface};
use crate::app::frame::sync::{brought_by, off_chain};
use crate::app::frame::{self, Link};
use crate::app::graph::Address;
use crate::app::level_tab::LevelTab;
use crate::app::{Action, App};

/// How many disagreements [`BodyCheck`] keeps.
const KEPT: usize = 32;

/// A page of the window: what the strip offers and the body shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Home (Workspace → Home), where a level or a package is picked.
    Home,
    /// The level's viewport and its tools. Pinned: first in the strip while
    /// a level is open, and the strip never closes it (File > Close
    /// scenario does). The map's tab is this page.
    World,
    /// The Tags home: every tag across the maps and packages. With no
    /// level open and no tab in front, the window is on it.
    Tags,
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
    /// The VR editor (`game:vr`).
    Vr,
    /// The paired game's session (`game:session`).
    Session,
    /// The paired game's renderer (`game:rendering`).
    Rendering,
    /// The paired game's objects and memory (`game:objects`).
    Objects,
    /// Device builds (`devices:builds`).
    Devices,
    /// Films and screenshots (`films:`, `film:`, `shot:`).
    Films,
    /// The write target's packages (`pkg:<target>`).
    Packages,
    /// The string tables (`text:Text`).
    Strings,
    /// The font editor (`font:Fonts`).
    Fonts,
}

impl LinkPage {
    pub const ALL: [LinkPage; 9] = [
        LinkPage::Vr,
        LinkPage::Session,
        LinkPage::Rendering,
        LinkPage::Objects,
        LinkPage::Devices,
        LinkPage::Films,
        LinkPage::Packages,
        LinkPage::Strings,
        LinkPage::Fonts,
    ];

    /// The page a link to `address` opens, if it opens one. A face of the
    /// game (`game:face/...`) opens none: it is the inspector's, on the
    /// Bench of the page in front.
    pub fn of(address: &Address) -> Option<LinkPage> {
        let Address::Other { kind, rest } = address else {
            return None;
        };
        Some(match (kind.as_str(), rest.as_str()) {
            ("game", "vr") => LinkPage::Vr,
            ("game", "session") => LinkPage::Session,
            ("game", "rendering") => LinkPage::Rendering,
            ("game", "objects") => LinkPage::Objects,
            ("devices", _) => LinkPage::Devices,
            ("pkg", _) => LinkPage::Packages,
            ("text", _) => LinkPage::Strings,
            ("font", _) => LinkPage::Fonts,
            (k, _) if crate::app::films::is_kind(k) => LinkPage::Films,
            _ => return None,
        })
    }

    /// Its key in `shell.tabs` and [`App::open_page`].
    pub fn key(self) -> &'static str {
        match self {
            LinkPage::Vr => "vr",
            LinkPage::Session => "session",
            LinkPage::Rendering => "rendering",
            LinkPage::Objects => "objects",
            LinkPage::Devices => "devices",
            LinkPage::Films => "films",
            LinkPage::Packages => "packages",
            LinkPage::Strings => "strings",
            LinkPage::Fonts => "fonts",
        }
    }

    pub fn from_key(key: &str) -> Option<LinkPage> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    /// Its name in the strip.
    pub fn title(self) -> &'static str {
        match self {
            LinkPage::Vr => "VR",
            LinkPage::Session => "Session",
            LinkPage::Rendering => "Rendering",
            LinkPage::Objects => "Objects",
            LinkPage::Devices => "Devices",
            LinkPage::Films => "Captures",
            LinkPage::Packages => "Packages",
            LinkPage::Strings => "Strings",
            LinkPage::Fonts => "Fonts",
        }
    }

    /// The body it draws: the Engine pages and Devices draw their own page
    /// ([`Body::Page`]); the others draw their link on the full-width
    /// Bench. None draws in the dock, whose Bench can be hidden.
    pub fn body(self) -> Body {
        match self {
            LinkPage::Session | LinkPage::Rendering | LinkPage::Objects | LinkPage::Devices => Body::Page(self),
            LinkPage::Vr | LinkPage::Films | LinkPage::Packages | LinkPage::Strings | LinkPage::Fonts => Body::Bench,
        }
    }

    /// The address it opens on the first time (`package` names the write
    /// target, for the packages).
    pub fn address(self, package: &str) -> Address {
        let other = |kind: &str, rest: &str| Address::Other { kind: kind.into(), rest: rest.into() };
        match self {
            LinkPage::Vr => other("game", "vr"),
            LinkPage::Session => other("game", "session"),
            LinkPage::Rendering => other("game", "rendering"),
            LinkPage::Objects => other("game", "objects"),
            LinkPage::Devices => other("devices", "builds"),
            LinkPage::Films => other(crate::app::films::LIBRARY, crate::app::films::LIBRARY_REST),
            LinkPage::Packages => other("pkg", package),
            LinkPage::Strings => other("text", "Text"),
            LinkPage::Fonts => other("font", "Fonts"),
        }
    }
}

/// What the window draws under the bar, named as
/// [`Frame::body_drawn`](crate::app::frame::Frame::body_drawn) names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// Home's page (`first_start`).
    Home,
    Scripts,
    Cinematics,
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
            Body::Home => "first_start",
            Body::Scripts => "scripts",
            Body::Cinematics => "cinematics",
            Body::Bench => "bench",
            Body::Dock => "dock",
            Body::Page(LinkPage::Session) => "page:session",
            Body::Page(LinkPage::Rendering) => "page:rendering",
            Body::Page(LinkPage::Objects) => "page:objects",
            Body::Page(LinkPage::Devices) => "page:devices",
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
        Surface::Textures | Surface::Playlists | Surface::UiScreens | Surface::Hud | Surface::Package
    )
}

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
            other => other.tool_id().expect("a tool document").to_owned(),
        }
    }

    /// A page's key, as `shell.tabs` answers it under `frame`.
    pub fn page_key(&self, page: Page) -> String {
        match page {
            Page::Home => "home".to_owned(),
            Page::World => "world".to_owned(),
            Page::Tags => "tags".to_owned(),
            Page::Scripts => "scripts".to_owned(),
            Page::Cinematics => "cinematics".to_owned(),
            Page::Link(link) => link.key().to_owned(),
            Page::Doc(doc) => self.doc_key(doc),
        }
    }

    /// A page's name in the strip.
    pub fn page_title(&self, page: Page) -> String {
        match page {
            Page::Home => "Home".to_owned(),
            Page::World => "World".to_owned(),
            Page::Tags => "Tags".to_owned(),
            Page::Scripts => "Scripts".to_owned(),
            Page::Cinematics => "Cinematics".to_owned(),
            Page::Link(link) => link.title().to_owned(),
            Page::Doc(doc) => self.doc_title(doc),
        }
    }

    /// The page in front, in this order: Home while Home is
    /// shown (`frame.home`); the link page whose link the chain is on; the
    /// Tags home while it is shown with no link of a tab in front; Home
    /// for an empty editor with nothing to open; else the front tab's
    /// page, the map's being World, or the level's Scripts or Cinematics
    /// when its tools are in front on that tab. No tab in front is World
    /// with a level open, the Tags home without one.
    pub fn front_page(&self) -> Page {
        if self.frame.home {
            return Page::Home;
        }
        let link = self.frame.chain.current();
        if let Some(page) = link.and_then(|l| LinkPage::of(&l.address)) {
            return Page::Link(page);
        }
        if self.frame.repository && (link.is_none() || self.browsing().is_some()) {
            return Page::Tags;
        }
        if self.starts_at_home() {
            return Page::Home;
        }
        match self.tabs.front {
            None if !self.tabs.has(Doc::Map) => Page::Tags,
            None | Some(Doc::Map) => self.level_page().unwrap_or(Page::World),
            Some(doc) => Page::Doc(doc),
        }
    }

    /// An empty editor starts at Home: Home's layout, no tab, link or
    /// tool editor in front, no level open, and none in the maps folder to
    /// show instead.
    fn starts_at_home(&self) -> bool {
        self.home_front()
            && self.workspace_start_page()
            && !self.frame.repository
            && self.frame.chain.current().is_none()
            && self.tabs.front.is_none_or(|d| !off_chain(d))
            && !(wide_surface(self.surface()) && self.tabs.front != Some(Doc::Map))
            && !self.session.is_open()
            && self.session.reference().is_none()
            && self.loaded_halo1().is_none()
            && self.halo2_map_entries().is_empty()
    }

    /// The level's Scripts and Cinematics are on the strip: a Halo 2 level
    /// is open in the map's tab.
    fn level_tools(&self) -> bool {
        self.tabs.has(Doc::Map) && self.session.is_open() && self.loaded_halo1().is_none()
    }

    /// The level's own page in front of World: Scripts or Cinematics,
    /// while the level's tools are in front (Here, its scenario or one of
    /// its placements on the chain).
    fn level_page(&self) -> Option<Page> {
        if !self.level_tools() || self.frame.repository {
            return None;
        }
        let tools = match self.frame.chain.current() {
            None => true,
            Some(link) => match &link.address {
                Address::Tag { key, .. } => {
                    key.group.0 == *b"scnr" && !frame::TAG_LENSES.contains(&link.lens.as_str())
                }
                Address::Other { kind, .. } => kind == "place",
                _ => false,
            },
        };
        match self.level_tab().filter(|_| tools)? {
            LevelTab::Scripts => Some(Page::Scripts),
            LevelTab::Cinematics => Some(Page::Cinematics),
            _ => None,
        }
    }

    /// The body a page draws: Home's page, the level's scripts or
    /// cinematics, a full-width editor (VR, the films, the packages, a
    /// tool's document whose tool has the width), else the dock.
    pub fn page_body(&self, page: Page) -> Body {
        match page {
            Page::Home => Body::Home,
            Page::Scripts => Body::Scripts,
            Page::Cinematics => Body::Cinematics,
            Page::World | Page::Tags => Body::Dock,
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

    /// The strip's pages, in order: World (pinned, while a level is open),
    /// Tags, the level's Scripts and Cinematics, the link pages in the
    /// order they opened (the one in front included), then every other
    /// open tab in tab order.
    pub fn strip_pages(&self) -> Vec<Page> {
        let mut pages = Vec::new();
        if self.tabs.has(Doc::Map) {
            pages.push(Page::World);
        }
        pages.push(Page::Tags);
        if self.level_tools() {
            pages.extend([Page::Scripts, Page::Cinematics]);
        }
        let mut links: Vec<LinkPage> = self.tabs.links.iter().map(|(page, _)| *page).collect();
        if let Page::Link(front) = self.front_page()
            && !links.contains(&front)
        {
            links.push(front);
        }
        pages.extend(links.into_iter().map(Page::Link));
        pages.extend(self.tabs.list().iter().filter(|t| t.doc != Doc::Map).map(|t| Page::Doc(t.doc)));
        pages
    }

    /// Keep the link pages in step with the chain: a link page's link in
    /// front (an old open action, a hop from a bench, `chain.*`) opens its
    /// page in the strip, and the page keeps the link it is on, so it comes
    /// back as it was left. Run after each action and before each frame
    /// reads its page.
    pub fn sync_pages(&mut self) {
        let Some(link) = self.frame.chain.current() else {
            return;
        };
        let Some(page) = LinkPage::of(&link.address) else {
            return;
        };
        let link = link.clone();
        match self.tabs.links.iter().position(|(p, _)| *p == page) {
            Some(i) => self.tabs.links[i].1 = link,
            None => self.tabs.links.push((page, link)),
        }
    }

    /// Bring the page `key` names to the front, the one way every menu row,
    /// strip click and `shell.open {page}` opens a page
    /// ([`Action::OpenPage`]):
    ///
    /// - a link page, opened on the link it was left on, else its first;
    /// - `home`, `tags` (the Tags home), `world`, `scripts`, `cinematics`;
    /// - `ui` and `hud`: their tool's tab, opened with no screen or HUD in
    ///   it when none is ([`Tabs::hold`](super::Tabs::hold));
    /// - an open tab by its key ([`Self::doc_key`]), or a tool document's
    ///   id (`playlists`, `rules`) that opens it.
    ///
    /// A page already open comes forward: there is one of each. `Err`
    /// names a key no page has, or a page that cannot open now.
    pub fn open_page(&mut self, key: &str) -> Result<(), String> {
        if let Some(page) = LinkPage::from_key(key) {
            self.open_link_page(page);
            return Ok(());
        }
        match key {
            "home" => {
                self.dispatch(Action::ShowHome);
                return Ok(());
            }
            "tags" => {
                self.show_tags_home();
                return Ok(());
            }
            "world" | "scripts" | "cinematics" => return self.open_level_page(key),
            "ui" | "hud" => {
                let doc = if key == "ui" { Doc::Ui } else { Doc::Hud };
                self.frame.home = false;
                self.frame.repository = false;
                self.tabs.hold(doc);
                self.sync_tool_tabs(false);
                self.dispatch(Action::FocusDoc(doc));
                return Ok(());
            }
            _ => {}
        }
        let open = self.tabs.list().iter().map(|t| t.doc).find(|&d| self.doc_key(d) == key);
        let doc = open
            .or_else(|| super::TOOL_DOCS.into_iter().find(|d| d.tool_id() == Some(key)))
            .ok_or_else(|| format!("no page is {key}: shell.tabs lists the keys under frame.strip"))?;
        let action = if self.tabs.has(doc) { Action::FocusDoc(doc) } else { Action::OpenDoc(doc) };
        self.dispatch(action);
        if !self.tabs.has(doc) {
            return Err(format!("{key} did not open"));
        }
        Ok(())
    }

    /// Whether [`Self::open_page`] knows `key`: a fixed page, a link page,
    /// `ui` or `hud`, an open tab's key or a tool document's id. A known
    /// key can still be refused (World with no level open).
    pub fn is_page_key(&self, key: &str) -> bool {
        LinkPage::from_key(key).is_some()
            || matches!(key, "home" | "tags" | "world" | "scripts" | "cinematics" | "ui" | "hud")
            || self.tabs.list().iter().any(|t| self.doc_key(t.doc) == key)
            || super::TOOL_DOCS.into_iter().any(|d| d.tool_id() == Some(key))
    }

    /// The Tags home in front (Content > Tag repo, the strip's Tags):
    /// Home gives way, and a link that is not a tag of every map leaves
    /// the chain.
    pub fn show_tags_home(&mut self) {
        self.frame.home = false;
        self.frame.repository = true;
        if !self.frame.chain.current().is_some_and(|link| {
            matches!(link.address, Address::Tag { .. }) && link.scope == frame::Scope::Everywhere
        }) {
            self.frame.chain.restore(None);
        }
    }

    /// World, Scripts or Cinematics in front: the open level's pages.
    /// World keeps the level's tool it was left on, unless that is Scripts
    /// or Cinematics, which are pages of their own.
    fn open_level_page(&mut self, key: &str) -> Result<(), String> {
        if !self.tabs.has(Doc::Map) {
            return Err(format!("{key} is the open level's: open a scenario first"));
        }
        if key != "world" && !self.level_tools() {
            return Err(format!("{key} is a Halo 2 level's: open one first"));
        }
        let tab = match (key, self.level_tab().unwrap_or_default()) {
            ("scripts", _) => LevelTab::Scripts,
            ("cinematics", _) => LevelTab::Cinematics,
            (_, LevelTab::Scripts | LevelTab::Cinematics) => LevelTab::Outliner,
            (_, kept) => kept,
        };
        self.frame.home = false;
        self.frame.repository = false;
        if !self.choose_level_tab(tab) {
            self.dispatch(Action::FocusDoc(Doc::Map));
        }
        Ok(())
    }

    /// A link page to the front, as the old open actions did: Home and the
    /// Tags home give way and the chain is that one link.
    pub(crate) fn open_link_page(&mut self, page: LinkPage) {
        self.frame.peek = None;
        self.frame.home = false;
        self.frame.repository = false;
        let kept = self.tabs.links.iter().find(|(p, _)| *p == page).map(|(_, l)| l.clone());
        match kept {
            Some(link) => {
                self.frame.chain.open(link);
            }
            // The films' first open reads the folder too.
            None if page == LinkPage::Films => self.open_films(),
            None => {
                let address = page.address(&self.write_target_name());
                self.frame.chain.open(Link {
                    address,
                    lens: "primary".into(),
                    selection: None,
                    scope: frame::Scope::Everywhere,
                });
            }
        }
        self.sync_pages();
    }

    /// Close a link page: it leaves the strip. In front, the page under it
    /// shows again: the front tab with its own bench, else Here.
    pub fn close_link_page(&mut self, page: LinkPage) {
        self.tabs.links.retain(|(p, _)| *p != page);
        let front = self.frame.chain.current().is_some_and(|l| LinkPage::of(&l.address) == Some(page));
        if front {
            self.frame.chain.restore(None);
            if let Some(doc) = self.tabs.front() {
                self.focus_document_bench(doc);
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
                json!({
                    "key": self.page_key(page),
                    "title": self.page_title(page),
                    "pinned": page == Page::World,
                    "front": page == front,
                })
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
            "history": history,
            "mismatches": {"count": check.count(), "kept": kept},
        })
    }
}
