//! Two documents at once (docs/apps/studio/frame.md, "Two documents at
//! once"). One is the page in front, as it is with no split. The other
//! *rests*: it is drawn, and nothing else. [`App::front_page`], the chain,
//! the tabs and the documents visited are those of the page in front, always.
//!
//! While a frame draws the half that rests, [`Drawing`] holds its link. The
//! screens that can rest ask [`App::drawn_link`] what they draw; everything
//! else asks for the front, and does not know there are two.

use super::App;
use super::frame::Link;
use super::shell::{Doc, Page};

/// Where the half that rests stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Foot,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Foot];

    pub fn id(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Top => "top",
            Side::Foot => "foot",
        }
    }

    pub fn opposite(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
            Side::Top => Side::Foot,
            Side::Foot => Side::Top,
        }
    }

    /// The line between the halves stands up.
    pub(crate) fn upright(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }

    /// It is the half at the left or the top.
    pub(crate) fn first(self) -> bool {
        matches!(self, Side::Left | Side::Top)
    }
}

/// The split view.
#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    /// The page that rests, and the link it rests on.
    pub page: Page,
    pub link: Option<Link>,
    pub side: Side,
    /// How much of the document's room it has.
    pub share: f32,
    /// The page last in front with it, and its link: what rests once this
    /// one comes to the front.
    front: Page,
    front_link: Option<Link>,
    /// Why the page in front has all the room for now.
    pub why: Option<String>,
}

/// What the part being drawn is of, while it is not the page in front.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawing {
    link: Option<Link>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The link of the page being drawn: the one in front, but for the half
    /// that rests.
    pub(crate) fn drawn_link(&self) -> Option<&Link> {
        match &self.frame.drawing {
            Some(d) => d.link.as_ref(),
            None => self.frame.chain.current(),
        }
    }

    pub(crate) fn drawn_link_mut(&mut self) -> Option<&mut Link> {
        match &mut self.frame.drawing {
            Some(d) => d.link.as_mut(),
            None => self.frame.chain.cursor.and_then(|i| self.frame.chain.links.get_mut(i)),
        }
    }

    /// Whether what is being drawn rests: it is seen, and does nothing.
    pub(crate) fn rests(&self) -> bool {
        self.frame.drawing.is_some()
    }

    /// `draw` a page that rests on `link`. The front is not changed.
    /// Its answer, and the link as `draw` left it.
    pub(crate) fn drawing<T>(&mut self, link: Option<Link>, draw: impl FnOnce(&mut App) -> T) -> (T, Option<Link>) {
        self.frame.drawing = Some(Drawing { link });
        let out = draw(self);
        (out, self.frame.drawing.take().and_then(|d| d.link))
    }

    /// The document that stands beside the page in front when that is moved
    /// to a side itself: the one used last.
    fn split_other(&self) -> Option<Page> {
        let (strip, front) = (self.strip_pages(), self.front_page());
        let used = self.tabs.history().iter().rev().map(|&doc| if doc == Doc::Map { Page::World } else { Page::Doc(doc) });
        let open = strip.iter().copied().filter(|p| matches!(p, Page::World | Page::Doc(_)));
        used.filter(|p| strip.contains(p)).chain(open).find(|p| *p != front)
    }

    /// What would rest if `page` were put at `side`, and where.
    pub(crate) fn split_as(&self, page: Page, side: Side) -> Result<(Page, Side), String> {
        if page != self.front_page() {
            return Ok((page, side));
        }
        let other = self.split_other().ok_or("Open a second document first")?;
        Ok((other, side.opposite()))
    }

    /// Put `page` at `side` of the document, the page in front beside it.
    /// The front stays where it is: moved itself, the document used last
    /// rests at the other side.
    pub fn split_beside(&mut self, page: Page, side: Side) -> Result<(), String> {
        if !self.strip_pages().contains(&page) {
            return Err("That tab is not open".to_owned());
        }
        let (page, side) = self.split_as(page, side)?;
        let link = self.link_of(page);
        let (front, front_link) = (self.front_page(), self.frame.chain.current().cloned());
        let share = self.frame.split.as_ref().filter(|s| s.side.upright() == side.upright()).map_or(0.5, |s| s.share);
        self.keep_tab(page);
        self.keep_tab(front);
        self.frame.split = Some(Split { page, link, side, share, front, front_link, why: None });
        Ok(())
    }

    /// The next tag opened does not take the tab of a page of the split.
    fn keep_tab(&mut self, page: Page) {
        if let Page::Doc(doc) = page {
            self.pin_doc(doc);
        }
    }

    pub fn split(&self) -> Option<&Split> {
        self.frame.split.as_ref()
    }

    /// Bring the page that rests to the front, as a press on its tab does:
    /// the page in front rests in its stead ([`Self::split_follows`]).
    pub(crate) fn split_turn(&mut self) {
        let Some(page) = self.split().map(|s| s.page) else { return };
        if let Page::Doc(doc) = page {
            self.dispatch(super::Action::FocusDoc(doc));
        } else if let Err(why) = self.open_page(&self.page_key(page)) {
            self.error(why);
        }
    }

    /// The page in front alone again. The other stays open in its tab.
    pub fn split_end(&mut self) {
        self.frame.split = None;
    }

    /// Follow the page in front, once a frame before it draws. One that
    /// comes forward out of the half that rests leaves its place to the page
    /// that was in front: `true` when it did. A page that `stands` beside
    /// another takes the front half; one that does not has all the room, and
    /// the split waits.
    pub(crate) fn split_follows(&mut self, stands: bool) -> bool {
        let Some(mut split) = self.frame.split.take() else { return false };
        let (front, strip) = (self.front_page(), self.strip_pages());
        let link = self.frame.chain.current().cloned();
        if !strip.contains(&split.page) {
            return false;
        }
        let turns = front == split.page;
        if turns {
            if split.front == front || !strip.contains(&split.front) {
                return false;
            }
            (split.page, split.link) = (split.front, split.front_link.take());
            (split.side, split.share) = (split.side.opposite(), 1.0 - split.share);
            self.keep_tab(split.page);
        }
        if turns || stands {
            (split.front, split.front_link) = (front, link);
        }
        self.frame.split = Some(split);
        turns
    }

    /// The link `page` rests on: the one its tab was left on, else the one a
    /// first open gives it.
    pub(crate) fn link_of(&self, page: Page) -> Option<Link> {
        use super::frame::Scope;
        let Page::Doc(doc @ Doc::Tag(id)) = page else { return None };
        if page == self.front_page() {
            return self.frame.chain.current().cloned();
        }
        if let Some(link) = self.tab_bench(doc) {
            return Some(link.clone());
        }
        let tag = self.tags.tag(id)?;
        let fields = cfg!(not(feature = "native")) || self.opens_as_fields(id);
        Some(Link {
            address: super::graph::Address::tag(&tags::repo::TagKey::new(tag.group, &tag.name)),
            lens: if fields { "data" } else { "primary" }.to_owned(),
            selection: None,
            scope: self.loaded_map().map_or(Scope::Everywhere, |map| Scope::Level(map.to_owned())),
        })
    }

    #[cfg(feature = "native")]
    fn opens_as_fields(&self, id: map::TagId) -> bool {
        self.as_fields(id)
    }

    #[cfg(not(feature = "native"))]
    fn opens_as_fields(&self, _id: map::TagId) -> bool {
        true
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "split_tests.rs"]
mod tests;
