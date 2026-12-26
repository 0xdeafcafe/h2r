//! One view per tag tab (docs/apps/studio/tag-editing.md, "The tag
//! sheet"): what the tab shows and where, kept apart for each tab so two
//! tabs never share a selection, a scroll, a search or the open elements.
//!
//! The tab in front is [`TagViews::live`]. Its search, open bars and panel
//! state are worked on in place (`App::tag_fields`, the Tags tool's
//! `PanelState`); its location (the scroll of each pane, the top row, the
//! path bar, the selection, the pane widths) is written here by the page
//! each frame, which `tag.view` reads. When another tag comes to the front
//! the page parks the live view's parts with it ([`TagViews::switch`]) and
//! puts back the parked view of the tag now in front, or a fresh one.

use std::collections::{BTreeSet, HashMap};

use map::TagId;
use serde_json::{Value, json};

use super::field_addr::FieldAddr;
use crate::fields::{PanelView, ViewSettings};

/// The navigation's field last focused on the page: the map, the tag and
/// the path (`ui::tags::TagsUi`), parked with the view so a tab brought
/// back does not focus it again.
pub type Focus = Option<(String, TagId, String)>;

/// Each pane's scroll, points from its top.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub form: f32,
    pub outline: f32,
    pub aside: f32,
}

/// What the drawer shows on a narrow page (under 1100 points), where the
/// aside does not fit beside the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawerPart {
    Preview,
    Links,
}

impl DrawerPart {
    pub const ALL: [DrawerPart; 2] = [DrawerPart::Preview, DrawerPart::Links];

    pub fn id(self) -> &'static str {
        match self {
            DrawerPart::Preview => "preview",
            DrawerPart::Links => "links",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DrawerPart::Preview => "Preview",
            DrawerPart::Links => "Links",
        }
    }
}

/// The widths the user dragged the outline and the aside to; `None`
/// follows the page's width class.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaneWidths {
    pub outline: Option<f32>,
    pub aside: Option<f32>,
}

/// Where the last frame drew the page's panes, screen points
/// `[x0, y0, x1, y1]`: what the layout tests and `tag.view` read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaneRects {
    pub path_bar: Option<[f32; 4]>,
    pub outline: Option<[f32; 4]>,
    pub form: Option<[f32; 4]>,
    pub aside: Option<[f32; 4]>,
    /// The folded aside's rail.
    pub rail: Option<[f32; 4]>,
    pub second: Option<[f32; 4]>,
    pub drawer: Option<[f32; 4]>,
}

/// One tab's view of a tag.
#[derive(Clone, Debug)]
pub struct TagView {
    /// The tag's address (`tag:weap:objects\weapons\rifle\battle_rifle`).
    pub address: String,
    /// Parked only: the search, Changed only, the tab and the open bars.
    pub settings: ViewSettings,
    /// Parked only: the open elements, the selection and the folds.
    pub panel: PanelView,
    /// Parked only: the navigation's field last focused.
    pub focus: Focus,
    /// Each pane's scroll as last drawn.
    pub scroll: Scroll,
    /// The scroll is to be put back on the next draw (a view brought back
    /// to the front).
    pub restore: bool,
    /// The outline lists the type's own section first (Weapon before Item
    /// before Object); off lists them in storage order.
    pub own_first: bool,
    /// The outline's open nodes, by node key (`outline::Node::key`).
    pub outline_open: BTreeSet<String>,
    /// The drawer's part on a narrow page; `None` is closed.
    pub drawer: Option<DrawerPart>,
    pub widths: PaneWidths,
    /// The width class last drawn: `narrow`, `medium` or `wide`.
    pub class: &'static str,
    /// The `tag.set` path of the form's topmost visible row.
    pub top_row: Option<String>,
    /// The path bar's crumbs as drawn.
    pub path_bar: Vec<String>,
    /// The selected row's address.
    pub selected: Option<FieldAddr>,
    pub drawn: PaneRects,
    /// The field search's chips, scope, results and selection
    /// (`ui/tags/search.rs`): another tab starts empty.
    pub find: FindView,
    /// The Changes second pane on a wide page: `None` follows the tag
    /// (beside the form while it has changes), else the user's choice.
    pub changes_beside: Option<bool>,
}

/// What the field search looks through (docs/apps/studio/tag-editing.md,
/// "Finding a field"). **Changed** is the form's `changed` setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FindMode {
    /// The schema's names, then the values.
    #[default]
    Names,
    Values,
    /// The values of references.
    Refs,
}

/// Where the field search looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FindScope {
    #[default]
    Tag,
    /// The element the form shows, its lists included.
    Element,
}

/// What a cached schema or value walk was made for: a new tag revision,
/// scope, query or chip makes another (and drops the older walk).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindKey {
    pub tag: TagId,
    pub rev: u64,
    /// The scope's element path (`""` the root).
    pub root: String,
    pub query: String,
    pub refs: bool,
}

/// One tab's field search (`ui/tags/search.rs`).
#[derive(Clone, Debug, Default)]
pub struct FindView {
    pub mode: FindMode,
    pub scope: FindScope,
    /// The result selected (its key): Up and Down, Cmd+G and Shift+Cmd+G
    /// step it, and the list stays while the form goes there.
    pub selected: Option<String>,
    /// Escape gave the outline back; the query is kept, and a new query
    /// shows the results again.
    pub hidden: bool,
    /// The query the last frame searched for.
    pub last_query: String,
    pub schema: Option<(FindKey, std::sync::Arc<crate::fields::find::Schema>)>,
    pub walk: Option<(FindKey, crate::fields::find::ValueWalk)>,
    /// Elements the value walk may reach before it waits for
    /// **Continue**; `None` after **Search all**.
    pub allow: Option<usize>,
}

impl Default for TagView {
    fn default() -> Self {
        Self {
            address: String::new(),
            settings: ViewSettings::default(),
            panel: PanelView::default(),
            focus: None,
            scroll: Scroll::default(),
            restore: false,
            own_first: true,
            outline_open: BTreeSet::new(),
            drawer: None,
            widths: PaneWidths::default(),
            class: "",
            top_row: None,
            path_bar: Vec::new(),
            selected: None,
            drawn: PaneRects::default(),
            find: FindView::default(),
            changes_beside: None,
        }
    }
}

impl TagView {
    pub fn new(address: &str) -> Self {
        Self { address: address.to_owned(), ..Self::default() }
    }

    /// The view's location as `tag.view` answers it: the tab (the chain
    /// link's), the selection, the path bar, the top row, the scroll and
    /// the panes.
    pub fn location(&self, tab: &str) -> Value {
        let rect = |r: Option<[f32; 4]>| r.map(|r| json!(r));
        json!({
            "address": self.address,
            "tab": tab,
            "selected": self.selected.as_ref().map(|a| json!({
                "tag": format!("{:#010x}", a.tag.0),
                "path": a.path.as_str(),
                "at": a.at,
                "len": a.len,
            })),
            "path_bar": self.path_bar,
            "top_row": self.top_row,
            "scroll": {"form": self.scroll.form, "outline": self.scroll.outline, "aside": self.scroll.aside},
            "class": self.class,
            "own_first": self.own_first,
            "drawer": self.drawer.map(DrawerPart::id),
            "widths": {"outline": self.widths.outline, "aside": self.widths.aside},
            "panes": {
                "path_bar": rect(self.drawn.path_bar),
                "outline": rect(self.drawn.outline),
                "form": rect(self.drawn.form),
                "aside": rect(self.drawn.aside),
                "rail": rect(self.drawn.rail),
                "second": rect(self.drawn.second),
                "drawer": rect(self.drawn.drawer),
            },
        })
    }
}

/// The views of every tag tab: the live one and the parked ones.
#[derive(Debug, Default)]
pub struct TagViews {
    pub live: TagView,
    parked: HashMap<String, TagView>,
    /// The parked addresses, oldest first: past [`Self::KEEP`] the oldest
    /// is dropped.
    order: Vec<String>,
}

/// The parts of a view that live elsewhere while it is in front.
pub type Parts = (ViewSettings, PanelView, Focus);

impl TagViews {
    /// Parked views kept.
    pub const KEEP: usize = 64;

    /// Bring `address`'s view to the front. `out` is the live view's parts
    /// as the page holds them; they are parked with it. Answers the parts
    /// of the view now in front (a fresh tab's defaults for a tag not
    /// seen), or `None` when `address` is already in front.
    pub fn switch(&mut self, address: &str, out: Parts) -> Option<Parts> {
        if self.live.address == address {
            return None;
        }
        let mut old = std::mem::take(&mut self.live);
        (old.settings, old.panel, old.focus) = out;
        if !old.address.is_empty() {
            self.order.retain(|a| a != &old.address);
            self.order.push(old.address.clone());
            self.parked.insert(old.address.clone(), old);
            if self.order.len() > Self::KEEP {
                let gone = self.order.remove(0);
                self.parked.remove(&gone);
            }
        }
        self.order.retain(|a| a != address);
        let mut next = self.parked.remove(address).unwrap_or_else(|| TagView::new(address));
        next.restore = true;
        let parts = (
            std::mem::take(&mut next.settings),
            std::mem::take(&mut next.panel),
            next.focus.take(),
        );
        self.live = next;
        Some(parts)
    }

    /// The parked forms follow a new order of a list, as the one in front
    /// does (`form::Shown::reordered`).
    pub fn reordered(&mut self, tag: TagId, list: &str, order: &[u32]) {
        for v in self.parked.values_mut() {
            v.settings.form.reordered(tag, list, order);
        }
    }

    /// A parked view, by its tag's address.
    pub fn parked(&self, address: &str) -> Option<&TagView> {
        self.parked.get(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(search: &str) -> Parts {
        let settings = ViewSettings { search: search.to_owned(), ..ViewSettings::default() };
        (settings, PanelView::default(), None)
    }

    #[test]
    fn two_tabs_keep_their_own_search_and_scroll() {
        let mut views = TagViews::default();
        let fresh = views.switch("tag:weap:a", parts("")).expect("a first tag comes to the front");
        assert!(fresh.0.search.is_empty());
        views.live.scroll.form = 420.0;
        views.live.top_row = Some("parts[3].name".into());
        // B comes to the front: A's search and scroll are parked.
        let b = views.switch("tag:weap:b", parts("speed")).unwrap();
        assert!(b.0.search.is_empty(), "a new tab has an empty query");
        assert_eq!(views.live.scroll, Scroll::default());
        assert!(views.live.restore);
        let parked = views.parked("tag:weap:a").expect("A is parked");
        assert_eq!(parked.settings.search, "speed");
        assert_eq!(parked.scroll.form, 420.0);
        views.live.scroll.form = 12.0;
        // Back to A: its parts and scroll come back, B's are parked.
        let a = views.switch("tag:weap:a", parts("")).unwrap();
        assert_eq!(a.0.search, "speed");
        assert_eq!(views.live.scroll.form, 420.0);
        assert_eq!(views.live.top_row.as_deref(), Some("parts[3].name"));
        assert!(views.live.restore, "the scroll is put back on the next draw");
        assert_eq!(views.parked("tag:weap:b").unwrap().scroll.form, 12.0);
        assert!(views.parked("tag:weap:a").is_none(), "the live view is not parked");
    }

    #[test]
    fn a_second_tab_starts_its_field_search_empty() {
        let mut views = TagViews::default();
        views.switch("tag:weap:a", parts("")).unwrap();
        views.live.find.mode = FindMode::Values;
        views.live.find.scope = FindScope::Element;
        views.live.find.selected = Some("parts[3].weight".into());
        views.live.find.last_query = "weight".into();
        views.switch("tag:weap:b", parts("weight")).unwrap();
        let fresh = &views.live.find;
        assert_eq!((fresh.mode, fresh.scope), (FindMode::Names, FindScope::Tag));
        assert!(fresh.selected.is_none() && fresh.last_query.is_empty() && fresh.walk.is_none());
        views.switch("tag:weap:a", parts("")).unwrap();
        assert_eq!(views.live.find.selected.as_deref(), Some("parts[3].weight"), "A's results come back with it");
        assert_eq!(views.live.find.mode, FindMode::Values);
    }

    #[test]
    fn the_tag_in_front_is_not_switched_again() {
        let mut views = TagViews::default();
        views.switch("tag:weap:a", parts("")).unwrap();
        views.live.scroll.form = 5.0;
        assert!(views.switch("tag:weap:a", parts("lost")).is_none());
        assert_eq!(views.live.scroll.form, 5.0);
    }

    #[test]
    fn the_oldest_parked_view_drops_past_the_cap() {
        let mut views = TagViews::default();
        for i in 0..=TagViews::KEEP + 1 {
            views.switch(&format!("tag:weap:{i}"), parts("")).unwrap();
        }
        assert!(views.parked("tag:weap:0").is_none());
        assert!(views.parked("tag:weap:2").is_some());
    }

    #[test]
    fn a_fresh_view_lists_its_own_fields_first() {
        assert!(TagView::new("tag:weap:a").own_first);
        let location = TagView::new("tag:weap:a").location("data");
        assert_eq!(location["tab"], "data");
        assert!(location["selected"].is_null());
    }
}
