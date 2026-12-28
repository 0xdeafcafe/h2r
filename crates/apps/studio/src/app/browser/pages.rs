//! The browser window's pages and tabs: Home, the level and its own pages, and a tab
//! for each open tag, under the native build's names (`app::shell`), so the
//! strip, the menus and the screens are the native build's own.
//!
//! The native window's tabs also hold the documents of tools the browser has
//! not got (playlists), and each keeps a dock layout. Here a tab is the
//! level, a tag, a material of our own, a sound, a picture of a package, the
//! script or the UI screens, and what is in front is read from the chain first, as there: [`App::front_page`].

use map::TagId;
use tags::repo::TagKey;

use super::every_map::held_by;
use super::{Action, App};
use crate::app::frame::{self, Link, Scope, TabOpen};
use crate::app::graph::Address;
use crate::app::game_setup::{MapMode, Saved, game_content};
use crate::app::level_tab::LevelTab;
use crate::app::shell::page;
use crate::app::shell::{CloseBatch, Dest, Doc, LinkPage, Page, told_apart};
use crate::app::tag_doc::{Access, TagAction};
use crate::app::{NavAction, kinds, tag_api};
use crate::web::gated;

#[path = "restart.rs"]
mod restart;

/// One tab.
#[derive(Clone, Debug)]
pub struct Tab {
    pub doc: Doc,
    /// The next tag previewed takes its place. An edit, a double-click or
    /// **Keep open** keeps it.
    pub preview: bool,
    /// The tag as it was left: its lens and scope.
    link: Option<Link>,
}

/// The open tabs, in order, and the one in front.
#[derive(Default)]
pub struct Tabs {
    open: Vec<Tab>,
    front: Option<Doc>,
    /// The open tabs that have been in front, least recently first.
    history: Vec<Doc>,
    /// The level's own pages open in the strip: its Skybox, its scripts, its
    /// cinematics.
    level: Vec<Page>,
    /// The one of them that shows while the level's tab is in front.
    own: Option<Page>,
    /// The tool pages open in the strip, in the order they opened.
    links: Vec<LinkPage>,
    /// The strip as the player set it out ([`App::move_tab`]); empty until a
    /// tab is moved.
    order: Vec<Page>,
    /// The tag tabs closed, the latest last.
    closed: Vec<TagId>,
    /// The tab whose document would go with changes nobody saved: a second
    /// Close in a row lets them go.
    asked: Option<Doc>,
    /// Home's tab was closed. With nothing else open it is there all the same.
    home_shut: bool,
}

impl Tabs {
    /// The open tabs that have been in front, least recently first.
    pub(in crate::app) fn history(&self) -> &[Doc] {
        &self.history
    }

    pub fn has(&self, doc: Doc) -> bool {
        self.open.iter().any(|t| t.doc == doc)
    }

    fn set_front(&mut self, doc: Doc) {
        self.front = Some(doc);
        self.history.retain(|&d| d != doc);
        self.history.push(doc);
    }

    /// Where the front goes when its tab closes.
    fn recent(&self) -> Option<Doc> {
        let used = self.history.iter().rev().copied().find(|&d| self.has(d));
        used.or_else(|| self.has(Doc::Map).then_some(Doc::Map))
    }
}

/// Why the browser does not open link page `page`, if it does not.
fn page_off(page: LinkPage) -> Option<String> {
    if let Some(row) = gated::of_page(page) {
        return Some(format!("{} is not in the browser: {}", page.title(), row.why));
    }
    (page == LinkPage::Kit).then(|| format!("{} is not in the browser: open it in h2studio", page.title()))
}

/// Whether the page has the editor of the kind of tag `group` is.
pub fn kind_here(group: map::FourCC) -> bool {
    let effect = matches!(&group.0, b"effe" | b"prt3" | b"deca" | b"lens" | b"ligh");
    let flat = cfg!(feature = "web-screens") && matches!(&group.0, b"nhdt" | b"hudg" | b"wgit" | b"wgtz" | b"wigl" | b"skin");
    effect || flat || group == super::shader::SHAD || matches!(&group.0, b"hlmt" | b"mode" | b"bipd" | b"vehi" | b"weap" | b"bitm" | b"jmad" | b"snd!" | b"lsnd" | b"udlg" | b"unic")
}

/// The tab a link that is no tag of the open map shows in: a screen of ours,
/// or a HUD of a package.
fn own_doc(address: &Address) -> Option<Doc> {
    match address {
        Address::Other { kind, .. } if kind == "screen" => Some(Doc::Ui),
        Address::Other { kind, .. } if kind == "hud" => Some(Doc::Hud),
        _ => None,
    }
}

impl App {
    /// Every open material of our own and every open sound has its tab.
    pub(super) fn sync_tabs(&mut self) {
        let materials = self.shader_graphs.all().iter().map(|g| Doc::Material(g.id));
        let own: Vec<Doc> = materials.chain(self.mixes.all().iter().map(|m| Doc::Sound(m.id))).collect();
        for doc in own.into_iter().filter(|&d| !self.tabs.has(d)).collect::<Vec<_>>() {
            self.add_tag(doc, false);
        }
    }

    /// The script's tab is there while one is open. `focus_new` brings it to
    /// the front.
    pub(crate) fn sync_tool_tabs(&mut self, focus_new: bool) {
        if !self.rules.opened {
            return;
        }
        self.add_tag(Doc::Rules, false);
        if focus_new {
            self.focus_doc(Doc::Rules);
        }
    }

    /// [`Self::open_doc`], by the native build's name.
    pub(super) fn open_tab(&mut self, doc: Doc) {
        self.open_doc(doc);
    }

    /// The open tabs, in order.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs.open
    }

    /// The link this tab was left on.
    pub(in crate::app) fn tab_bench(&self, doc: Doc) -> Option<&Link> {
        self.tabs.open.iter().find(|t| t.doc == doc)?.link.as_ref()
    }

    /// The screen or the HUD `doc`'s tab is on, `None` for the page of them
    /// all.
    fn own_link(&self, doc: Doc) -> Option<&Link> {
        let now = self.frame.chain.current();
        if self.tabs.front == Some(doc) && now.is_none_or(|l| LinkPage::of(&l.address).is_none()) {
            return now.filter(|l| own_doc(&l.address) == Some(doc));
        }
        self.tab_bench(doc)
    }

    /// [`Self::own_link`]'s last word: what it is called.
    fn own_name(&self, doc: Doc) -> Option<&str> {
        let Address::Other { rest, .. } = &self.own_link(doc)?.address else { return None };
        rest.rsplit('/').next()
    }

    /// The document of the page in front.
    pub(in crate::app) fn visible_doc(&self) -> Option<Doc> {
        match self.front_page() {
            Page::Doc(doc) => Some(doc),
            Page::Link(_) | Page::Tag => None,
            _ => self.tabs.has(Doc::Map).then_some(Doc::Map),
        }
    }

    /// The tab in front.
    pub fn front_doc(&self) -> Option<Doc> {
        self.tabs.front
    }

    /// The page in front: the tool page the chain is on, else the front
    /// tab's, the level's being World or the page of it that was opened over
    /// it. With nothing open, Home.
    pub fn front_page(&self) -> Page {
        if let Some(page) = self.frame.chain.current().and_then(|l| LinkPage::of(&l.address)) {
            return Page::Link(page);
        }
        match self.tabs.front {
            Some(Doc::Map) => self.tabs.own.unwrap_or(Page::World),
            Some(doc) => Page::Doc(doc),
            None if self.tabs.has(Doc::Map) => self.tabs.own.unwrap_or(Page::World),
            None => Page::Link(LinkPage::Home),
        }
    }

    /// The strip: Home, the level and its own pages, the tool pages and the
    /// tags.
    pub fn strip_pages(&self) -> Vec<Page> {
        let home = Page::Link(LinkPage::Home);
        let mut pages = Vec::new();
        pages.extend((!self.tabs.home_shut || self.front_page() == home).then_some(home));
        pages.extend(self.tabs.has(Doc::Map).then_some(Page::World));
        pages.extend(&self.tabs.level);
        pages.extend(self.tabs.links.iter().map(|&p| Page::Link(p)));
        pages.extend(self.tabs.open.iter().map(|t| t.doc).filter(|&d| d != Doc::Map).map(Page::Doc));
        page::arranged(pages, &self.tabs.order)
    }

    /// Put `page`'s tab in the gap `slot` of the strip, counted with the tab
    /// still where it is. Home and the level stay first.
    pub fn move_tab(&mut self, page: Page, slot: usize) {
        self.tabs.order = page::moved(self.strip_pages(), page, slot);
    }

    /// Every tab's name, told apart from a twin, with `* ` while it has
    /// unsaved edits.
    pub fn tab_names(&self) -> Vec<(Doc, String)> {
        let docs: Vec<Doc> = self.tabs.open.iter().map(|t| t.doc).collect();
        let titles: Vec<_> = docs.iter().map(|&d| self.doc_title(d)).collect();
        let keys: Vec<_> = docs.iter().map(|&d| self.page_key(Page::Doc(d))).collect();
        let mark = |doc: Doc, title: String| if self.doc_dirty(doc) { format!("* {title}") } else { title };
        docs.iter().zip(told_apart(&titles, &keys)).map(|(&doc, title)| (doc, mark(doc, title))).collect()
    }

    pub fn doc_title(&self, doc: Doc) -> String {
        match doc {
            Doc::Map => self.loaded_map().map_or_else(|| "map".to_owned(), |map| self.name_of_map(map)),
            Doc::Tag(id) => match self.tags.tag(id) {
                Some(t) => format!("{}.{}", tag_api::display_name(&self.tags, id), kinds::group_id(t.group)),
                None => "Missing tag".to_owned(),
            },
            Doc::Material(id) => self.shader_graphs.get(id).map(|g| g.title()).unwrap_or_default(),
            Doc::Rules => self.rules.display_name(),
            Doc::Sound(id) => self.mixes.get(id).map(|m| m.title()).unwrap_or_default(),
            Doc::Ui => self.own_name(doc).unwrap_or("Menus and HUD").to_owned(),
            Doc::Hud => self.own_name(doc).unwrap_or("HUD").to_owned(),
            Doc::Package => self.package_document.name().unwrap_or("Package").to_owned(),
            Doc::Skulls => "Skulls".to_owned(),
            Doc::Campaigns => "Campaigns".to_owned(),
            Doc::Playlists => "Playlists".to_owned(),
            Doc::Forge => self.forge_variants.open.as_ref().map_or_else(|| "Forge variant".to_owned(), |open| open.doc.title.clone()),
            Doc::GameContent => "Game content".to_owned(),
            Doc::SourceAsset(_) => self.source_asset(doc).map(|s| s.title().to_owned()).unwrap_or_default(),
            // No other document opens here.
            _ => String::new(),
        }
    }

    pub fn page_title(&self, page: Page) -> String {
        match page {
            Page::World => "World".to_owned(),
            Page::Link(LinkPage::Guide) => crate::app::guide::title(self.guide_page()).to_owned(),
            Page::Link(LinkPage::ShortFilm) => self.film.title(),
            Page::Link(link) => link.title().to_owned(),
            Page::Doc(doc) => self.doc_title(doc),
            Page::Tag => "Tag".to_owned(),
            Page::Scripts => "Scripts".to_owned(),
            Page::Cinematics => "Cinematics".to_owned(),
            Page::Sky => "Sky".to_owned(),
        }
    }

    /// A page's key, which [`Self::open_page`] opens it by.
    pub fn page_key(&self, page: Page) -> String {
        match page {
            Page::World | Page::Doc(Doc::Map) => "world".to_owned(),
            Page::Sky => "sky".to_owned(),
            Page::Link(link) => link.key().to_owned(),
            Page::Scripts => "scripts".to_owned(),
            Page::Cinematics => "cinematics".to_owned(),
            Page::Doc(Doc::Tag(id)) => match self.tags.tag(id) {
                Some(t) => Address::tag(&TagKey::new(t.group, &t.name)).to_string(),
                None => format!("tag:{:#010x}", id.0),
            },
            Page::Doc(Doc::Material(id)) => format!("material:{id}"),
            Page::Doc(Doc::Rules) => "rules".to_owned(),
            Page::Doc(Doc::Skulls) => "skulls".to_owned(),
            Page::Doc(Doc::Campaigns) => "campaigns".to_owned(),
            Page::Doc(Doc::Playlists) => "playlists".to_owned(),
            Page::Doc(Doc::Forge) => "forge".to_owned(),
            Page::Doc(Doc::GameContent) => game_content::KIND.to_owned(),
            Page::Doc(doc @ (Doc::Ui | Doc::Hud)) => match self.own_link(doc) {
                Some(link) => link.address.to_string(),
                None => if doc == Doc::Ui { "ui" } else { "hud" }.to_owned(),
            },
            Page::Doc(Doc::Sound(id)) => format!("mix:{id}"),
            Page::Doc(doc @ Doc::SourceAsset(_)) => self.source_asset(doc).map(|s| s.id.clone()).unwrap_or_default(),
            Page::Doc(Doc::Package) => format!("package:{}", self.package_document.id().unwrap_or_default()),
            other => format!("{other:?}"),
        }
    }

    /// The open level has edits it was not saved with.
    pub fn level_unsaved(&self) -> bool {
        self.map_edited()
    }

    /// The tab's document has edits the map on the disc has not.
    pub fn doc_dirty(&self, doc: Doc) -> bool {
        match doc {
            Doc::Tag(id) => self.tags.is_changed(id) || self.picture_dirty(id) || self.clips_unsaved().iter().any(|(_, graph)| *graph == id) || self.lines_unsaved(Some(id)),
            Doc::SourceAsset(_) => self.own_picture(doc).is_some_and(|own| self.pixels.is_edited(&own.tag)),
            Doc::Map => self.map_edited() || self.events_unsaved(),
            Doc::Material(id) => self.shader_graphs.get(id).is_ok_and(|g| g.is_changed()),
            Doc::Rules => self.rules.dirty(),
            Doc::Ui => self.screens_dirty(),
            Doc::Skulls => self.game_setup.skulls.dirty(),
            Doc::Campaigns => self.game_setup.campaign.dirty(),
            Doc::Playlists => self.hoppers.is_dirty(),
            Doc::Forge => self.forge_variants.open.as_ref().is_some_and(|open| open.dirty()),
            Doc::Sound(id) => self.mixes.get(id).is_ok_and(|m| m.is_changed()),
            _ => false,
        }
    }

    /// Where the edits of a tag's tab go: the open level's map. None for the
    /// level's own tab and a tag that is not written.
    pub fn tab_scope(&self, doc: Doc) -> Option<Scope> {
        let Doc::Tag(id) = doc else { return None };
        self.tags.tag(id).filter(|t| t.access == Access::Edit)?;
        Some(self.loaded_map().map_or(Scope::Everywhere, |m| Scope::Level(m.to_owned())))
    }

    /// The tag in front, by its tab.
    pub fn front_tag_doc(&self) -> Option<TagId> {
        match self.front_page() {
            Page::Doc(Doc::Tag(id)) => Some(id),
            _ => None,
        }
    }

    // ---- opening and closing ---------------------------------------------

    /// The level is open: its tab is there, in front unless a tag's is.
    pub(super) fn hold_level(&mut self) {
        if !self.tabs.has(Doc::Map) {
            self.tabs.open.insert(0, Tab { doc: Doc::Map, preview: false, link: None });
        }
        if self.tabs.front.is_none() {
            self.focus_doc(Doc::Map);
        }
    }

    /// The level is closed: its tab goes, and the one before it comes to the
    /// front.
    pub(super) fn drop_level(&mut self) {
        self.tabs.open.retain(|t| t.doc != Doc::Map);
        self.tabs.level.clear();
        self.tabs.own = None;
        self.tabs.history.retain(|&d| d != Doc::Map);
        if self.tabs.front == Some(Doc::Map) {
            self.tabs.front = None;
            if let Some(next) = self.tabs.recent() {
                self.focus_doc(next);
            }
        }
    }

    /// No map is open: its tabs go with it, and the materials of our own,
    /// the script, the sounds, the package and the tool pages stay.
    pub(super) fn close_tabs(&mut self) {
        let mut open = std::mem::take(&mut self.tabs.open);
        open.retain(|t| matches!(t.doc, Doc::Material(_) | Doc::Rules | Doc::Ui | Doc::Hud | Doc::Skulls | Doc::Campaigns | Doc::Playlists | Doc::GameContent | Doc::Forge | Doc::Sound(_) | Doc::Package | Doc::SourceAsset(_)));
        let links = std::mem::take(&mut self.tabs.links);
        self.tabs = Tabs { open, links, ..Tabs::default() };
        self.frame.chain = Default::default();
    }

    /// The link of tag `id`: the one its tab was left on, else its fields.
    /// A kind whose page is here opens on it, and any other on its fields.
    fn tag_link(&self, id: TagId) -> Option<Link> {
        if let Some(link) = self.tabs.open.iter().find(|t| t.doc == Doc::Tag(id)).and_then(|t| t.link.clone()) {
            return Some(link);
        }
        let t = self.tags.tag(id)?;
        Some(Link {
            address: Address::tag(&TagKey::new(t.group, &t.name)),
            lens: if kind_here(t.group) { "primary" } else { "data" }.to_owned(),
            selection: None,
            scope: self.tab_scope(Doc::Tag(id)).unwrap_or(Scope::Everywhere),
        })
    }

    /// Open `doc`'s tab, or bring it forward. A single click in a tag list
    /// asks for the preview tab, once ([`frame::Frame::tab_open`]).
    pub(in crate::app) fn open_doc(&mut self, doc: Doc) {
        let preview = std::mem::take(&mut self.frame.tab_open) == TabOpen::Preview;
        match doc {
            Doc::Map if self.tabs.has(Doc::Map) => self.tabs.own = None,
            Doc::Map => return self.error("no level is open"),
            Doc::Tag(id) if self.tags.tag(id).is_none() => {
                return self.error(format!("no tag {:#010x} in the open map", id.0));
            }
            Doc::Tag(_) => self.add_tag(doc, preview),
            Doc::Material(id) if self.shader_graphs.get(id).is_ok() => self.add_tag(doc, false),
            // With no script opened yet it is a blank one.
            Doc::Rules => {
                self.rules.opened = true;
                self.add_tag(doc, false);
            }
            Doc::Skulls | Doc::Campaigns | Doc::Playlists | Doc::GameContent => self.add_tag(doc, false),
            Doc::Forge if self.forge_variants.open.is_some() => self.add_tag(doc, false),
            Doc::Ui | Doc::Hud => match self.screens_off() {
                None => self.add_tag(doc, false),
                Some(why) => return self.error(why),
            },
            Doc::Sound(id) if self.mixes.get(id).is_ok() => self.add_tag(doc, false),
            Doc::SourceAsset(_) if self.own_picture(doc).is_some() || self.camera_track_tab(doc).is_some() => self.add_tag(doc, false),
            // One tab, for the package read last.
            Doc::Package if self.package_document.read.is_some() => self.add_tag(doc, false),
            _ => return self.error("that document is not in the browser: open it in h2studio"),
        }
        self.focus_doc(doc);
    }

    fn add_tag(&mut self, doc: Doc, preview: bool) {
        let tab = Tab { doc, preview, link: None };
        if let Some(open) = self.tabs.open.iter_mut().find(|t| t.doc == doc) {
            open.preview &= preview;
            return;
        }
        match self.tabs.open.iter().position(|t| t.preview).filter(|_| preview) {
            Some(i) => {
                let replaced = self.tabs.open[i].doc;
                self.tabs.history.retain(|&d| d != replaced);
                self.tabs.open[i] = tab;
            }
            None => self.tabs.open.push(tab),
        }
    }

    /// Bring `doc`'s tab to the front, on the link it was left on.
    pub(in crate::app) fn focus_doc(&mut self, doc: Doc) {
        if !self.tabs.has(doc) {
            return;
        }
        self.keep_link();
        let link = match doc {
            Doc::Tag(id) => {
                self.run_map_tag(TagAction::Select(id));
                self.tag_link(id)
            }
            _ => self.tab_bench(doc).cloned(),
        };
        let on = link.as_ref().and_then(|link| {
            self.frame.chain.links.iter().rposition(|l| l.address == link.address)
        });
        match (link, on) {
            (None, _) => self.frame.chain.restore(None),
            (_, Some(i)) => self.frame.chain.restore(Some(i)),
            (Some(link), None) => {
                self.frame.chain.open(link);
            }
        }
        self.tabs.set_front(doc);
        self.doc_trail.visit(doc);
    }

    /// Has tag `to` in the place of the tag in front: its tab, the page it
    /// is looked at in and the way that was come by stay. One with a tab of
    /// its own is shown in that.
    pub(crate) fn turn_tag(&mut self, to: TagId) -> Result<(), String> {
        let address = self.tags.tag(to).map(|t| Address::tag(&TagKey::new(t.group, &t.name))).ok_or("no such tag")?;
        let Some(from @ Doc::Tag(_)) = self.front_doc() else { return Err("no tag is in front".to_owned()) };
        let chain = &mut self.frame.chain;
        let link = chain.cursor.and_then(|c| chain.links.get_mut(c)).ok_or("no tag is in front")?;
        (link.address, link.selection) = (address, None);
        let to = Doc::Tag(to);
        if !self.tabs.has(to) {
            for tab in self.tabs.open.iter_mut().filter(|t| t.doc == from) {
                (tab.doc, tab.link) = (to, None);
            }
            for doc in self.tabs.history.iter_mut().filter(|d| **d == from) {
                *doc = to;
            }
            for page in self.tabs.order.iter_mut().filter(|p| **p == Page::Doc(from)) {
                *page = Page::Doc(to);
            }
            self.tabs.front = Some(to);
        }
        self.focus_doc(to);
        Ok(())
    }

    /// The front tab keeps the link it is left on.
    fn keep_link(&mut self) {
        if let Some(front @ (Doc::Ui | Doc::Hud)) = self.tabs.front {
            let link = self.own_link(front).cloned();
            if let Some(tab) = self.tabs.open.iter_mut().find(|t| t.doc == front) {
                tab.link = link;
            }
            return;
        }
        let Some(front @ Doc::Tag(id)) = self.tabs.front else { return };
        let Some(link) = self.frame.chain.current().filter(|l| self.tag_at(&l.address) == Some(id)).cloned() else { return };
        if let Some(tab) = self.tabs.open.iter_mut().find(|t| t.doc == front) {
            tab.link = Some(link);
        }
    }

    /// The tag of the open map `address` names. Of two with one name, the
    /// one selected.
    fn tag_at(&self, address: &Address) -> Option<TagId> {
        let Address::Tag { key, .. } = address else { return None };
        let is = |t: &crate::app::tag_doc::TagEntry| t.group == key.group && t.name.eq_ignore_ascii_case(&key.path);
        let picked = self.tags.selected.filter(|&id| self.tags.tag(id).is_some_and(is));
        picked.or_else(|| self.tags.tags().iter().find(|t| is(t)).map(|t| t.id))
    }

    /// A link reached on the chain (a reference followed, a step back) brings
    /// its tag's tab to the front. Run once a frame, before the page draws.
    pub(crate) fn sync_chain(&mut self) {
        if self.follow_package_link() {
            return;
        }
        let Some(link) = self.frame.chain.current() else { return };
        if let Some(doc) = own_doc(&link.address).filter(|&doc| self.tabs.front != Some(doc) && self.screens_off().is_none()) {
            self.add_tag(doc, false);
            self.tabs.set_front(doc);
            self.doc_trail.visit(doc);
            return;
        }
        let Address::Tag { key, .. } = &link.address else { return };
        // The scenario's own page is the level.
        let level = key.group.0 == *b"scnr" && link.lens == "primary" && self.tabs.has(Doc::Map);
        let doc = match (level, self.tag_at(&link.address)) {
            (true, _) => Doc::Map,
            (_, Some(id)) => Doc::Tag(id),
            (_, None) => return,
        };
        if self.tabs.front == Some(doc) {
            return;
        }
        match doc {
            Doc::Map => {}
            _ => {
                let preview = std::mem::take(&mut self.frame.tab_open) == TabOpen::Preview;
                self.add_tag(doc, preview);
            }
        }
        if let Doc::Tag(id) = doc {
            self.run_map_tag(TagAction::Select(id));
        }
        self.tabs.set_front(doc);
        self.doc_trail.visit(doc);
    }

    /// Something else was asked for since a Close was held back.
    pub(super) fn closes_after_all(&mut self) {
        self.tabs.asked = None;
    }

    /// What closing `doc` drops for good, and what to do about it.
    fn goes_with(&self, doc: Doc) -> Option<&'static str> {
        match doc {
            Doc::Material(_) if self.doc_dirty(doc) => {
                Some("has changes that are not saved. Close it again to drop them, or File > Save the material first")
            }
            Doc::Rules | Doc::Ui | Doc::Skulls | Doc::Campaigns | Doc::Playlists | Doc::Forge if self.doc_dirty(doc) => Some("has changes that are not saved. Close it again to drop them, or save it first"),
            Doc::Sound(_) if self.doc_dirty(doc) => {
                Some("has changes that are not saved. Close it again to drop them, or File > Save the sound first")
            }
            Doc::SourceAsset(_) if self.doc_dirty(doc) => {
                Some("has changes that are not saved. Close it again to drop them, or File > Save the picture first")
            }
            _ => None,
        }
    }

    /// What is not saved of a material of our own, the script or a sound goes with its tab, so one with
    /// something to lose is closed on the second ask in a row.
    pub(super) fn close_doc(&mut self, doc: Doc) {
        if let Some(what) = self.goes_with(doc)
            && self.tabs.asked.replace(doc) != Some(doc)
        {
            let name = self.doc_title(doc);
            return self.error(format!("{name} {what}"));
        }
        // What the mode shows is taken off the level first.
        if doc == Doc::Forge && self.forge_mode_on() && let Err(why) = self.forge_mode_set(false) {
            return self.error(why);
        }
        match doc {
            Doc::Forge => {
                self.forge_variants.open = None;
                self.forge_variants.picker = false;
                self.forge_variants.armed = None;
            }
            Doc::Material(id) => {
                let _ = self.shader_graphs.close(id, true);
            }
            Doc::Sound(id) => {
                if self.mix_playing() == Some(id) {
                    self.mix_stop(false);
                }
                self.mixes.close(id);
            }
            Doc::SourceAsset(n) => {
                if let Some(own) = self.own_picture(doc) {
                    self.pixels.forget(&own.tag);
                }
                self.source_assets[n] = None;
            }
            Doc::Rules => {
                self.rules.revert();
                self.rules.replacing = None;
                self.rules.opened = false;
            }
            Doc::Ui => self.close_screens(),
            Doc::Playlists => self.close_playlists(),
            Doc::Skulls => {
                self.open_one_discard(Saved::Skulls);
                self.game_setup.skulls.pending = None;
            }
            Doc::Campaigns => {
                self.open_one_discard(Saved::Campaign);
                self.game_setup.campaign.pending = None;
            }
            _ => {}
        }
        self.tabs.asked = None;
        // The level closes with its map (File > Close map).
        let Some(at) = self.tabs.open.iter().position(|t| t.doc == doc).filter(|_| doc != Doc::Map) else { return };
        if let Doc::Tag(id) = doc {
            self.tabs.closed.retain(|&c| c != id);
            self.tabs.closed.push(id);
        }
        self.tabs.open.remove(at);
        self.tabs.history.retain(|&d| d != doc);
        if self.tabs.front != Some(doc) {
            return;
        }
        self.tabs.front = None;
        // A tool page over the tab stays in front.
        if matches!(self.frame.chain.current().and_then(|l| LinkPage::of(&l.address)), Some(p) if p != LinkPage::Home) {
            self.tabs.front = self.tabs.recent();
            return;
        }
        self.frame.chain.restore(None);
        if let Some(next) = self.tabs.recent() {
            self.focus_doc(next);
        }
    }

    pub fn pin_doc(&mut self, doc: Doc) {
        if let Some(tab) = self.tabs.open.iter_mut().find(|t| t.doc == doc) {
            tab.preview = false;
        }
    }

    pub fn unpin_doc(&mut self, doc: Doc) {
        if let Some(tab) = self.tabs.open.iter_mut().find(|t| t.doc == doc && matches!(t.doc, Doc::Tag(_))) {
            tab.preview = true;
        }
    }

    /// The tabs a tab menu's batch close takes: saved ones, never the level's.
    pub fn batch_close(&self, doc: Doc, batch: CloseBatch) -> Vec<Doc> {
        let strip = self.strip_pages();
        let place = |doc| strip.iter().position(|p| *p == if doc == Doc::Map { Page::World } else { Page::Doc(doc) });
        let at = place(doc);
        let takes = |d: Doc| match batch {
            CloseBatch::Others => d != doc,
            CloseBatch::Right => at.is_some() && place(d) > at,
            CloseBatch::Saved => true,
        };
        self.tabs.open.iter().map(|t| t.doc).filter(|&d| takes(d) && d != Doc::Map && !self.doc_dirty(d)).collect()
    }

    pub fn batch_close_off(&self, doc: Doc, batch: CloseBatch) -> Option<&'static str> {
        if !self.batch_close(doc, batch).is_empty() {
            return None;
        }
        Some(match batch {
            CloseBatch::Others => "No other tag without edits is open",
            CloseBatch::Right => "No tag without edits to the right",
            CloseBatch::Saved => "No tag without edits is open",
        })
    }

    pub fn reopenable(&self) -> Option<TagId> {
        let back = |id: &TagId| self.tags.tag(*id).is_some() && !self.tabs.has(Doc::Tag(*id));
        self.tabs.closed.iter().rev().copied().find(back)
    }

    pub fn reopen_off(&self) -> Option<&'static str> {
        self.reopenable().is_none().then_some("No closed tag tab to reopen")
    }

    pub fn reopen_closed(&mut self) {
        let Some(id) = self.reopenable() else {
            return self.info("No closed tag tab to reopen");
        };
        self.tabs.closed.retain(|&c| c != id);
        self.open_doc(Doc::Tag(id));
    }

    /// Open a tag in a kept tab just after the one in front, which stays in
    /// front. Whether a tab is open for it.
    pub fn open_tag_beside(&mut self, id: TagId) -> bool {
        let doc = Doc::Tag(id);
        if self.tags.tag(id).is_none() {
            return false;
        }
        if self.tabs.has(doc) {
            self.pin_doc(doc);
            return true;
        }
        let front = self.tabs.front.and_then(|f| self.tabs.open.iter().position(|t| t.doc == f));
        let at = front.map_or(self.tabs.open.len(), |i| i + 1);
        self.tabs.open.insert(at, Tab { doc, preview: false, link: None });
        true
    }

    // ---- pages -------------------------------------------------------------

    /// The World in front.
    pub fn open_world(&mut self) -> Result<(), String> {
        if !self.tabs.has(Doc::Map) {
            return Err("no level is open".to_owned());
        }
        self.tabs.own = None;
        self.focus_doc(Doc::Map);
        Ok(())
    }

    /// Bring `page` of the open level to the front, opening it.
    fn open_level_page(&mut self, page: Page) -> Result<(), String> {
        if !self.tabs.has(Doc::Map) {
            return Err(format!("{} is a page of the level's: open the level first", self.page_title(page)));
        }
        if !self.tabs.level.contains(&page) {
            self.tabs.level.push(page);
        }
        self.tabs.own = Some(page);
        self.focus_doc(Doc::Map);
        Ok(())
    }

    /// Whether the level has its tools here.
    pub(crate) fn level_tools(&self) -> bool {
        self.tabs.has(Doc::Map) && self.session.is_open()
    }

    /// The level with `tab` of its tools in front: the Skybox has a page of
    /// its own, and the rest are the World's.
    pub fn choose_level_tab(&mut self, tab: LevelTab) -> bool {
        if self.session.is_open() {
            self.show_mode(MapMode::ALL.into_iter().find(|mode| mode.tab() == tab));
        }
        let opened = if tab == LevelTab::Sky { self.open_level_page(Page::Sky) } else { self.open_world() };
        opened.is_ok()
    }

    /// Open or bring forward the page `key` names ([`Self::page_key`]).
    pub fn open_page(&mut self, key: &str) -> Result<(), String> {
        if matches!(key, "packages" | "changes" | "patches") {
            self.open_working_package();
            return Ok(());
        }
        if key == "review" {
            return self.open_page("history");
        }
        if let Some(id) = key.strip_prefix("pkg:") {
            return self.open_page(&format!("package:{id}"));
        }
        if key == "world" {
            return self.open_world();
        }
        let own = match key {
            "sky" => Some(Page::Sky),
            "scripts" => Some(Page::Scripts),
            "cinematics" => Some(Page::Cinematics),
            _ => None,
        };
        if let Some(page) = own {
            return self.open_level_page(page);
        }
        if let Some(id) = key.strip_prefix("material:").and_then(|id| id.parse().ok()) {
            self.open_doc(Doc::Material(id));
            return Ok(());
        }
        if key == "forge" {
            self.open_forge();
            return Ok(());
        }
        let own = match key {
            "rules" => Some(Doc::Rules),
            "skulls" => Some(Doc::Skulls),
            "campaigns" => Some(Doc::Campaigns),
            "playlists" => Some(Doc::Playlists),
            game_content::KIND => Some(Doc::GameContent),
            _ => None,
        };
        if let Some(doc) = own {
            self.open_doc(doc);
            return Ok(());
        }
        if matches!(key, "ui" | "hud") || key.starts_with("screen:") || key.starts_with("hud:") {
            return match self.screens_off() {
                Some(why) => Err(why.to_owned()),
                None => self.open_flat(key),
            };
        }
        if let Some(id) = key.strip_prefix("mix:").and_then(|id| id.parse().ok()) {
            self.open_doc(Doc::Sound(id));
            return Ok(());
        }
        if key.starts_with("item:") {
            return if self.open_source_asset(key, true) { Ok(()) } else { Err(format!("{key} is no picture and no camera track of a package here")) };
        }
        if let Some(id) = key.strip_prefix("package:") {
            self.open_package_document(id);
            return Ok(());
        }
        if let Some(page) = LinkPage::from_key(key) {
            if let Some(why) = page_off(page) {
                return Err(why);
            }
            self.open_tool_page(page);
            return Ok(());
        }
        let address = Address::parse(key)?;
        if LinkPage::of(&address) == Some(LinkPage::Guide) {
            return self.go(Dest::Hop { address, lens: "primary".to_owned() });
        }
        let id = self.tag_at(&address).ok_or_else(|| format!("the open map has no {key}"))?;
        self.open_doc(Doc::Tag(id));
        Ok(())
    }

    /// Open `doc`'s tab on `address`, or on the page of them all.
    pub(in crate::app) fn open_on(&mut self, doc: Doc, address: Option<Address>) {
        if self.tabs.front == Some(doc) {
            self.frame.chain.restore(None);
        }
        if let Some(tab) = self.tabs.open.iter_mut().find(|t| t.doc == doc) {
            tab.link = None;
        }
        self.open_doc(doc);
        if let Some(address) = address {
            self.frame.chain.open(Link { address, lens: "primary".to_owned(), selection: None, scope: Scope::Everywhere });
        }
    }

    /// Open link page `page`, or bring it forward.
    pub fn open_tool_page(&mut self, page: LinkPage) {
        if let Some(why) = page_off(page) {
            return self.error(why);
        }
        self.hold_page(page);
        // The guide comes back on the page it was left on.
        let address = if page == LinkPage::Guide { crate::app::guide::address(&format!("guide:{}", self.guide_page())) } else { None };
        let link = Link { address: address.unwrap_or_else(|| page.address()), lens: "primary".to_owned(), selection: None, scope: Scope::Everywhere };
        self.frame.chain.open(link);
    }

    /// [`Self::open_tool_page`], as the native build calls it.
    pub(crate) fn open_link_page(&mut self, page: LinkPage) {
        self.open_tool_page(page);
    }

    /// A short film, or New short film, is in front.
    pub(crate) fn film_in_front(&self) -> bool {
        self.front_page() == Page::Link(LinkPage::ShortFilm)
    }

    /// Link page `page` is on the strip, and the tab in front keeps its link.
    fn hold_page(&mut self, page: LinkPage) {
        self.keep_link();
        if page == LinkPage::Home {
            self.tabs.home_shut = false;
        } else if !self.tabs.links.contains(&page) {
            self.tabs.links.push(page);
        }
    }

    /// Take link page `page` off the strip. In front, it gives way to the
    /// tab it was over.
    pub fn close_tool_page(&mut self, page: LinkPage) {
        self.tabs.home_shut |= page == LinkPage::Home;
        self.tabs.links.retain(|&p| p != page);
        if self.front_page() == Page::Link(page) {
            self.leave_link();
        }
    }

    pub fn close_link_page(&mut self, page: LinkPage) {
        self.close_tool_page(page);
    }

    /// Take a page of the level's own off the strip. In front, it gives way
    /// to the level.
    pub fn close_level_page(&mut self, page: Page) {
        self.tabs.level.retain(|&p| p != page);
        self.tabs.own = self.tabs.own.filter(|&p| p != page);
    }

    /// Home, if it is in front, gives way to what is behind it.
    pub(crate) fn leave_home(&mut self) {
        if self.front_page() == Page::Link(LinkPage::Home) {
            self.leave_link();
        }
    }

    fn leave_link(&mut self) {
        self.frame.chain.restore(None);
        if let Some(doc) = self.tabs.front.or_else(|| self.tabs.recent()) {
            self.focus_doc(doc);
        }
    }

    /// Where a deep link goes, or why it does not.
    pub fn go(&mut self, dest: Dest) -> Result<(), String> {
        match dest {
            Dest::Key(key) => self.open_page(&key),
            Dest::Doc(doc) => {
                self.open_doc(doc);
                if self.tabs.has(doc) { Ok(()) } else { Err("that document is not in the browser".to_owned()) }
            }
            Dest::Field { asset, field } => {
                self.open_page(&asset)?;
                let tag = self.front_tag_doc().ok_or_else(|| format!("{asset} did not open"))?;
                self.navigate(NavAction::Go { tag, path: Some(field), element: None })
            }
            Dest::Level => self.open_world(),
            Dest::Hop { address, lens } => {
                if self.open_package_link(&address, &lens) {
                    return Ok(());
                }
                if let Some(why) = LinkPage::of(&address).and_then(page_off) {
                    return Err(why);
                }
                if matches!(address, Address::Tag { .. }) && self.tag_at(&address).is_none() {
                    let levels = self.levels_with(&address);
                    let held = if levels.is_empty() { String::new() } else { format!(". {}", held_by(&levels)) };
                    return Err(format!("the open map has no {address}{held}"));
                }
                match LinkPage::of(&address) {
                    Some(page) => self.hold_page(page),
                    None => self.keep_link(),
                }
                let scope = frame::scope_for(&self.frame.chain, self.loaded_map(), None);
                self.frame.chain.hop(Link { address, lens, selection: None, scope });
                self.sync_chain();
                Ok(())
            }
        }
    }

    /// A tag navigation, with the tag it lands on in front.
    pub(super) fn go_to_tag(&mut self, action: NavAction) -> Result<(), String> {
        // One field of a tag is shown among all of them.
        let field = matches!(action, NavAction::Go { path: Some(_), .. });
        self.navigate(action)?;
        if let Some(id) = self.tags.selected
            && self.front_page() != Page::Doc(Doc::Tag(id))
        {
            self.open_doc(Doc::Tag(id));
        }
        let at = self.frame.chain.cursor.filter(|_| field);
        if let Some(link) = at.and_then(|at| self.frame.chain.links.get_mut(at))
            && matches!(&link.address, Address::Tag { key, .. } if kind_here(key.group))
            && link.lens == "primary"
        {
            link.lens = "data".to_owned();
        }
        Ok(())
    }

    /// Bring the page after the one in front of the strip forward, or the
    /// one before, round its ends.
    pub(crate) fn step_page(&mut self, forward: bool) {
        let (pages, front) = (self.menus_folded(self.strip_pages()), self.front_page());
        let at = pages.iter().position(|p| *p == front).unwrap_or(0);
        let by = if forward { 1 } else { pages.len() - 1 };
        let to = (at + by) % pages.len();
        let key = self.page_key(pages[to]);
        if let Err(why) = self.open_page(&key) {
            self.error(why);
        }
    }

    /// The tabs' own commands.
    pub(super) fn dispatch_tab(&mut self, action: Action) {
        match action {
            Action::OpenDoc(doc) => self.open_doc(doc),
            Action::FocusDoc(doc) => self.focus_doc(doc),
            Action::CloseDoc(doc) => self.close_doc(doc),
            Action::PinDoc(doc, true) => self.pin_doc(doc),
            Action::PinDoc(doc, false) => self.unpin_doc(doc),
            Action::OpenTagBeside(id) => {
                self.open_tag_beside(id);
            }
            Action::ReopenClosed => self.reopen_closed(),
            Action::CloseBatch(doc, batch) => {
                let Some(doc) = doc.or(self.tabs.front) else { return };
                for d in self.batch_close(doc, batch) {
                    self.close_doc(d);
                }
            }
            _ => {}
        }
    }
}
