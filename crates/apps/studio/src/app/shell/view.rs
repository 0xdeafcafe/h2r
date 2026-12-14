//! One description of the frame (docs/apps/studio/frame.md, "Pages and
//! focus"): the page in front, the pages the strip offers, and the body the
//! front page draws, all read from the app's state. Each frame
//! `ui::frame` compares the body it drew ([`Frame::body_drawn`]) with the
//! one described here and keeps every disagreement ([`App::check_body`]);
//! `shell.tabs` answers both under `frame`.
//!
//! [`Frame::body_drawn`]: crate::app::frame::Frame::body_drawn

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::Doc;
use crate::app::App;
use crate::app::level_tab::LevelTab;

/// How many disagreements [`BodyCheck`] keeps.
const KEPT: usize = 32;

/// A page of the window: what the strip offers and the body shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Home (Workspace → Home), where a level or a package is picked.
    Home,
    /// Device builds, over Home's area.
    Devices,
    /// The level's viewport and its tools. Pinned: it is in the strip with
    /// no level open and never closes. The map's tab is this page.
    World,
    /// The Tags home: every tag across the maps and packages.
    Tags,
    /// The open level's scripts.
    Scripts,
    /// The open level's cinematics.
    Cinematics,
    /// An open document other than the map.
    Doc(Doc),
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
}

impl Body {
    pub fn id(self) -> &'static str {
        match self {
            Body::Home => "first_start",
            Body::Scripts => "scripts",
            Body::Cinematics => "cinematics",
            Body::Bench => "bench",
            Body::Dock => "dock",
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
            Page::Devices => "devices".to_owned(),
            Page::World => "world".to_owned(),
            Page::Tags => "tags".to_owned(),
            Page::Scripts => "scripts".to_owned(),
            Page::Cinematics => "cinematics".to_owned(),
            Page::Doc(doc) => self.doc_key(doc),
        }
    }

    /// A page's name in the strip.
    pub fn page_title(&self, page: Page) -> String {
        match page {
            Page::Home => "Home".to_owned(),
            Page::Devices => "Devices".to_owned(),
            Page::World => "World".to_owned(),
            Page::Tags => "Tags".to_owned(),
            Page::Scripts => "Scripts".to_owned(),
            Page::Cinematics => "Cinematics".to_owned(),
            Page::Doc(doc) => self.doc_title(doc),
        }
    }

    /// The page in front. Home while Home is shown (`frame.home`, or the
    /// Project scope); the Tags home while it is shown with no link in
    /// front; else the front tab's page, the map's being World, or the
    /// level's Scripts or Cinematics when the map is in front on that tool.
    /// No tab in front is World.
    pub fn front_page(&self) -> Page {
        if self.frame.home {
            return if self.frame.devices { Page::Devices } else { Page::Home };
        }
        if self.home_front() {
            return Page::Home;
        }
        if self.frame.repository && self.frame.chain.current().is_none() {
            return Page::Tags;
        }
        match self.tabs.front {
            None | Some(Doc::Map) => self.level_page().unwrap_or(Page::World),
            Some(doc) => Page::Doc(doc),
        }
    }

    /// The level's own page in front of World: Scripts or Cinematics.
    fn level_page(&self) -> Option<Page> {
        let level = self.session.is_open() && self.loaded_halo1().is_none() && !self.frame.repository;
        match self.level_tab().filter(|_| level)? {
            LevelTab::Scripts => Some(Page::Scripts),
            LevelTab::Cinematics => Some(Page::Cinematics),
            _ => None,
        }
    }

    /// The body a page draws: Home's page, the level's scripts or
    /// cinematics, a full-width editor for a tool document (playlists, a
    /// script, game setup, a screen, a HUD, a package), else the dock.
    pub fn page_body(&self, page: Page) -> Body {
        match page {
            Page::Home | Page::Devices => Body::Home,
            Page::Scripts => Body::Scripts,
            Page::Cinematics => Body::Cinematics,
            Page::World | Page::Tags => Body::Dock,
            Page::Doc(doc) => match doc {
                Doc::Playlists | Doc::Ui | Doc::Hud | Doc::Rules | Doc::GameSetup | Doc::Package => Body::Bench,
                Doc::Map | Doc::Tag(_) | Doc::Voice | Doc::Forge | Doc::SourceAsset(_) => Body::Dock,
            },
        }
    }

    /// The strip's pages, in order: World (pinned), Tags, the level's
    /// Scripts and Cinematics while a level is open, then every other open
    /// tab in tab order.
    pub fn strip_pages(&self) -> Vec<Page> {
        let mut pages = vec![Page::World, Page::Tags];
        if self.tabs.has(Doc::Map) && self.session.is_open() && self.loaded_halo1().is_none() {
            pages.extend([Page::Scripts, Page::Cinematics]);
        }
        pages.extend(self.tabs.list().iter().filter(|t| t.doc != Doc::Map).map(|t| Page::Doc(t.doc)));
        pages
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
