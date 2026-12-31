//! The Library's tags (docs/apps/studio/frame.md, "The Library"): every tag
//! of what it lists by path, the folders of its path as a file tree with the count
//! of the tags under each, a tag by name with its kind at
//! the right; or the tags a package or the open level's edits change.
//! Only the rows of the open folders are drawn, through a list clipper.
//! Words typed list the matches flat and ranked (**As a list**, the
//! default), count them against the tags searched and move a cursor with Up
//! and Down; the tag picked can be gone to in the whole tree. **In
//! folders** the words keep the tree to the tags they match by name, class
//! and path: every folder on a match's path open, the folders with none
//! gone. A folder can still be shut, and clearing the words gives back the
//! folders that were open (`tag_tree::Folds`).
//! A click shows the tag, Enter or a double-click keeps its tab, Alt shows
//! its fields; rows offer the shared hover card (`tags::preview::offer`).
//! The tree follows the chain: the tag in front is the one selected, its
//! folders open. The browser lists the open map's tags, or every map's once
//! they are read (`every_map`), and no package's.
#[cfg(feature = "native")]
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Weak};

use dear_imgui_rs::{Key, ListClipper, MouseButton, Ui};
use serde_json::{Value, json};

mod objects;
mod words;
pub(crate) use words::{group_code, grouped};
pub(super) use words::{editor_lens, open_editor, open_fields};

#[cfg(feature = "native")]
use super::kit::button;
use super::kit::button::{Tool, ToolHit};
use super::kit::layout::{Area, Dock, Len, solve};
use super::kit::icon::Icon;
use super::kit::menu::{self, MenuRow};
use super::kit::row::{self, Row};
use super::kit::tips::Tip;
use super::kit::tokens::size;
use super::kit::drag::{self, Cargo, Carried};
use super::kit::touch::Touch;
use super::kit::weapon_mark;
use super::kit::feedback;
#[cfg(not(feature = "native"))]
use super::kit::feedback::Level;
use super::kit::keys;
use super::kit::field;
use super::tag_explorer;
use super::tag_tree::{self, Node, Tag, Tree};
use super::tags::{class, preview};
use crate::app::frame::{LibraryScope, NodeType, TagsHome};
#[cfg(feature = "native")]
use crate::app::commands::catalogue::{self, Menu, Run};
use crate::app::graph::Address;
use crate::app::kinds;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

#[cfg(feature = "native")]
pub(super) mod converted;
#[cfg(not(feature = "native"))]
mod every_map;
mod row_menu;

const TYPES: [(&str, &str); 9] = [
    ("", "All types"),
    ("T", "Tag data"),
    ("M", "Model"),
    ("H", "Material"),
    ("B", "Bitmap"),
    ("S", "Sound"),
    ("A", "Animation"),
    ("F", "Effect"),
    ("U", "Screen or HUD"),
];
const ORIGINS: [(&str, &str); 3] = [("", "All origins"), ("disc", "Disc"), ("map pack", "Map pack")];


/// What the enabled packages do to the tags, of one reading of them.
#[cfg(feature = "native")]
struct PackageMarks {
    set: Arc<::workspace::GameSet>,
    /// Your own packages: how each tag is changed.
    own: BTreeMap<String, &'static str>,
    /// The packages that ship with the game: the name of the one that
    /// changes each tag. Their tags do not count as changed.
    shipped: BTreeMap<String, String>,
}

/// The tags of a scope with its filters applied, before any words. Every
/// level's run to tens of thousands and a search asks for them at each key,
/// so they are listed again only when what they are of changes.
#[derive(Clone)]
struct Listed {
    /// What was asked for, without the words and how they are arranged.
    of: Value,
    /// The library they were read from.
    library: Option<Weak<crate::app::graph::Index>>,
    tags: Arc<Vec<Tag>>,
    /// How the Objects view names them.
    known: Option<Arc<objects::Known>>,
}

impl Listed {
    /// The part of `query` a list is of.
    fn part(query: &Value) -> Value {
        let mut of = query.clone();
        if let Some(of) = of.as_object_mut() {
            for typed in ["text", "search_tree", "by_type", "recent"] {
                of.remove(typed);
            }
        }
        of
    }

    fn is_of(&self, of: &Value, library: Option<&Weak<crate::app::graph::Index>>) -> bool {
        let same = match (&self.library, library) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        };
        same && self.of == *of
    }
}

enum View {
    Reading,
    Objects(objects::Outline),
    /// The tree, and while words filter it in folder order, how many tags
    /// they were matched against: it holds the matches only.
    Tree(Tree, Option<usize>),
    Search {
        tags: Vec<Tag>,
        /// How many tags the words were matched against.
        total: usize,
    },
}

impl View {
    /// What it lists, for `chain.layout`.
    #[cfg(feature = "native")]
    fn found(&self, words: &str, took: std::time::Duration) -> Option<crate::app::frame::LibraryFound> {
        let (shown, total, first) = match self {
            View::Reading => return None,
            View::Objects(out) => (out.shown, out.total, out.first(10)),
            View::Tree(tree, of) => (tree.total, of.unwrap_or(tree.total), Vec::new()),
            View::Search { tags, total } => (tags.len(), *total, tags.iter().take(10).map(|t| t.address.clone()).collect()),
        };
        Some(crate::app::frame::LibraryFound { words: words.to_owned(), shown, total, first, took: took.as_secs_f64() * 1000.0 })
    }
}

#[derive(Default)]
pub struct LibraryUi {
    #[cfg(feature = "native")]
    converted: converted::Results,
    text: String,
    /// The two views keep independent searches. Tags also keeps the class
    /// and origin filters while the user is looking at Objects.
    other_text: String,
    objects_active: bool,
    /// The Library showed Objects when it was last drawn.
    pub(super) objects_shown: bool,
    other_filters: (usize, usize, Vec<String>),
    cutout_rev: Option<u64>,
    ty: usize,
    origin: usize,
    /// The query the tree was read for, and the answer.
    read: Option<(Value, Result<View, String>)>,
    /// The tags the words are matched against, as they were last listed.
    listed: Option<Listed>,
    /// Addresses of tags in the open level, refreshed when its document changes.
    /// Only visible rows ask the live document about changed bytes.
    level_tags: HashMap<String, map::TagId>,
    level_rev: Option<u64>,
    level_count: usize,
    #[cfg(feature = "native")]
    package_marks: Option<PackageMarks>,
    /// The changed tags: those your own packages change or add and those
    /// edited in the open level; how often they were read, and at what
    /// revision.
    changed: Vec<Tag>,
    changed_reads: u64,
    changed_rev: Option<u64>,
    /// The filter by level was asked for, and the words in its search.
    levels_ask: bool,
    level_words: String,
    /// The folders that are open, by path, and while words filter the
    /// tree in folder order, the ones shut.
    folds: tag_tree::Folds,
    object_cursor: Option<usize>,
    selected: Option<String>,
    /// The tag under the keyboard in the last draw of the Tags list.
    copy_from: Option<String>,
    /// The tag in front of the chain last frame; a change selects it.
    front_seen: Option<String>,
    /// What was selected in the level when the list was last drawn.
    placed_seen: Vec<(scenario_edit::BlockKind, usize)>,
    /// A tag to scroll to once.
    reveal: Option<String>,
    /// The result cursor was last moved by the keyboard, so its row has the
    /// hover card; a pointer movement takes it back.
    keyboard: bool,
    /// The Art bible list shows in place of the tags.
    #[cfg(feature = "native")]
    bible: bool,
    #[cfg(feature = "native")]
    bible_state: super::reference::BibleUi,
    /// A row's **What uses it**: the tag that opens shows that pane in
    /// front, once.
    pub(super) show_uses: bool,
    link_folders: Option<LinkFolders>,
}

struct LinkFolders {
    from: crate::app::interact::LinkField,
    view: Value,
    rev: u64,
    counts: Vec<usize>,
}

fn count_fitting(tree: &Tree, fits: impl Fn(&str) -> bool) -> Vec<usize> {
    let mut counts = vec![0; tree.nodes.len()];
    for (i, node) in tree.nodes.iter().enumerate().rev() {
        counts[i] = match node {
            Node::Tag { address, .. } => usize::from(fits(address)),
            Node::Folder { children, .. } => children.iter().map(|&child| counts[child]).sum(),
        };
    }
    counts
}

impl LibraryUi {
    pub(super) fn choose_objects(&mut self, app: &mut App, objects: bool) {
        app.frame.tags_home.objects = objects;
        if self.objects_active == objects {
            return;
        }
        self.objects_active = objects;
        std::mem::swap(&mut self.text, &mut self.other_text);
        std::mem::swap(&mut self.ty, &mut self.other_filters.0);
        std::mem::swap(&mut self.origin, &mut self.other_filters.1);
        std::mem::swap(&mut app.frame.tags_home.maps, &mut self.other_filters.2);
        if objects && !matches!(app.library_scope(), LibraryScope::Everything | LibraryScope::Scenario) {
            app.set_library_scope(LibraryScope::Scenario);
        }
        self.reveal.clone_from(&self.selected);
    }

    pub(super) fn copy_tag(&self) -> Option<Action> {
        copy_path(self.copy_from.as_deref()?)
    }

    pub(super) fn leave_tags(&mut self) {
        self.copy_from = None;
    }

    /// The addresses of the tags last read.
    pub fn shown(&self) -> Vec<String> {
        #[cfg(feature = "native")]
        if !self.objects_active && converted::game(&self.text).is_some() {
            return self.converted.shown();
        }
        match &self.read {
            Some((_, Ok(View::Objects(outline)))) => outline.addresses(),
            Some((_, Ok(View::Tree(tree, _)))) => tree.addresses(),
            Some((_, Ok(View::Search { tags, .. }))) => tags.iter().map(|t| t.address.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// The tags under the folder at `path` as the tree last read them (its
    /// filters applied): `(name, group, address)`.
    pub fn tags_under(&self, path: &str) -> Vec<(String, String, String)> {
        match &self.read {
            Some((_, Ok(View::Objects(outline)))) => outline.under(path),
            Some((_, Ok(View::Tree(tree, _)))) => {
                tree.under(path).into_iter().map(|(n, g, a)| (n.to_owned(), g.to_owned(), a.to_owned())).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Whether the pane shows the art bible's list in place of the
    /// tags, so the empty bench asks for a card, not a tag.
    #[cfg(feature = "native")]
    pub(super) fn showing_bible(&self) -> bool {
        self.bible
    }

    /// Show the art bible's list in place of the tags, or the tags.
    #[cfg(feature = "native")]
    pub(super) fn show_bible(&mut self, on: bool) {
        self.bible = on;
    }

    /// Draw the art bible's list, `height` high.
    #[cfg(feature = "native")]
    pub(super) fn art_bible(&mut self, ui: &Ui, app: &mut App, height: f32) {
        crate::ui::kit::pane::window::inset(ui, "##tag-bible", [0.0, height], || {
            super::reference::library(ui, app, &mut self.bible_state, &mut self.text, "here", false);
        });
    }

    /// Every tag again: the words, the class, the origin and the levels go.
    fn show_all(&mut self, app: &mut App) {
        self.text.clear();
        (self.ty, self.origin) = (0, 0);
        #[cfg(feature = "native")]
        {
            self.bible = false;
        }
        app.frame.tags_home.maps.clear();
    }

    #[cfg(feature = "native")]
    fn package_mark(&self, address: &str) -> Option<&'static str> {
        self.package_marks.as_ref().and_then(|m| m.own.get(address).copied())
    }

    /// The package of the game's own that changes the tag.
    #[cfg(feature = "native")]
    fn shipped_by(&self, address: &str) -> Option<&str> {
        self.package_marks.as_ref().and_then(|m| m.shipped.get(address)).map(String::as_str)
    }

    /// The browser marks no tag as a package's.
    #[cfg(not(feature = "native"))]
    fn package_mark(&self, _address: &str) -> Option<&'static str> {
        None
    }

    #[cfg(not(feature = "native"))]
    fn shipped_by(&self, _address: &str) -> Option<&str> {
        None
    }

    /// Read what marks the rows again when the level or the packages
    /// changed; the changed tags wait while the mouse is down (`held`), so
    /// a drag does not read them every frame. Answers how many there are.
    pub(super) fn read_marks(&mut self, app: &mut App, held: bool) -> usize {
        let name = address_of;
        let level = level_rev(app);
        if self.level_rev != Some(level) || self.level_count != app.tags.tags().len() {
            app.sync_tags();
            self.level_count = app.tags.tags().len();
            self.level_tags = app.tags.tags().iter().map(|t| (name(t), t.id)).collect();
            self.level_rev = Some(level);
        }
        // An edit makes a new set too: both wait for a held mouse.
        if held && self.changed_rev.is_some() {
            return self.changed.len();
        }
        #[cfg(feature = "native")]
        {
            let set = app.package_set();
            if self.package_marks.as_ref().is_none_or(|m| !Arc::ptr_eq(&m.set, &set)) {
                let (own, shipped) = (crate::app::assets::package_tag_marks(&set), crate::app::assets::shipped_tag_marks(&set));
                self.package_marks = Some(PackageMarks { set, own, shipped });
                self.changed_rev = None;
            }
        }
        let rev = app.tags.rev();
        if self.changed_rev != Some(rev) {
            self.changed_rev = Some(rev);
            #[cfg(feature = "native")]
            let mut found: BTreeSet<String> = self.package_marks.iter().flat_map(|m| m.own.keys().cloned()).collect();
            #[cfg(not(feature = "native"))]
            let mut found = BTreeSet::<String>::new();
            found.extend(app.tags.tags().iter().filter(|t| app.tags.is_changed(t.id)).map(name));
            if self.changed.iter().map(|t| &t.address).ne(found.iter()) {
                self.changed = found.into_iter().filter_map(tag_at).collect();
                self.changed_reads += 1;
            }
        }
        self.changed.len()
    }

    /// What the list is narrowed to, in words; `None` when it is not.
    fn told(&self, home: &TagsHome) -> Option<String> {
        let (_, Ok(view)) = self.read.as_ref()? else { return None };
        let count = match view {
            View::Objects(o) if o.shown < o.total => format!("{} of {}", grouped(o.shown), grouped(o.total)),
            View::Objects(o) if self.ty > 0 || self.origin > 0 || !home.maps.is_empty() => format!("{} tags", grouped(o.shown)),
            View::Search { tags, total } if tags.len() < *total => format!("{} of {}", grouped(tags.len()), grouped(*total)),
            View::Tree(tree, Some(of)) => format!("{} of {}", grouped(tree.total), grouped(*of)),
            View::Tree(tree, None) if self.ty > 0 || self.origin > 0 || !home.maps.is_empty() => format!("{} tags", grouped(tree.total)),
            _ => return None,
        };
        if home.maps.is_empty() {
            return Some(count);
        }
        let how = if home.shared { "in each of" } else { "only in" };
        Some(format!("{count} {how} {}", home.maps.join(", ")))
    }

    /// Read the tags again when what is asked for changed: the library's,
    /// or those of `scope`, narrowed to the words and the filters.
    fn answer(&mut self, app: &mut App, home: &TagsHome, tk: &Tokens, scope: LibraryScope, index: Option<&crate::app::graph::Index>) {
        let by_maps = !home.maps.is_empty() || !tk.maps.is_empty();
        let mut query = self.query(home);
        query["scope"] = json!(scope.id());
        let book = if home.objects {
            match objects::prepare(app, scope) {
                Ok(Some(book)) => {
                    query["object_generation"] = json!(app.objects.generation);
                    query["recent"] = json!(home.recent_objects);
                    query["world"] = json!(self.level_rev);
                    Some(book)
                }
                Ok(None) => {
                    crate::perf::keep_drawing("tag references");
                    if !matches!(&self.read, Some((old, Ok(View::Objects(_))))
                        if old["scope"] == query["scope"] && old["world"] == json!(self.level_rev)) {
                        self.read = Some((Value::Null, Ok(View::Reading)));
                    }
                    return;
                }
                Err(why) => {
                    self.read = Some((query, Err(why)));
                    return;
                }
            }
        } else { None };
        if by_maps {
            query["index"] = json!(index.is_some());
        }
        // The tags of a scope that is not the whole library, read here.
        let changed = matches!(scope, LibraryScope::Changed | LibraryScope::Favourites);
        let mut own: Option<Vec<Tag>> = None;
        match scope {
            #[cfg(feature = "native")]
            LibraryScope::Everything => {}
            #[cfg(not(feature = "native"))]
            LibraryScope::Everything => query["every"] = json!(app.every_map.rev()),
            LibraryScope::Changed => query["changed"] = json!(self.changed_reads),
            LibraryScope::Scenario => query["level"] = json!([self.level_rev, self.level_count]),
            LibraryScope::Favourites => {
                let doc = app.shown_tags();
                let found = app.saved_tags(false).into_iter().filter_map(|id| doc.tag(id)).map(address_of);
                let tags: Vec<Tag> = found.filter_map(tag_at).collect();
                query["favourites"] = json!(tags.iter().map(|t| &t.address).collect::<Vec<_>>());
                own = Some(tags);
            }
        }
        if self.read.as_ref().is_some_and(|(q, r)| *q == query && r.is_ok()) {
            return;
        }
        if let Some((old, Ok(View::Objects(_)))) = &self.read
            && home.objects && self.reveal.is_none() && tk.text.is_empty()
            && (old["object_generation"] != query["object_generation"] || old["recent"] != query["recent"] || old["scope"] != query["scope"])
        {
            self.reveal.clone_from(&self.selected);
        }
        self.object_cursor = None;
        #[cfg(feature = "native")]
        let began = std::time::Instant::now();
        let of = Listed::part(&query);
        let library = app.index_now().as_ref().map(Arc::downgrade);
        let kept = self.listed.take().filter(|l| l.is_of(&of, library.as_ref()));
        let listed = match kept {
            Some(listed) => Ok(listed),
            None => self.list_again(app, home, tk, scope, index, &query, own).map(|tags| {
                let tags = Arc::new(tags);
                let known = book.as_deref().map(|book| Arc::new(objects::Known::of(book, tags.clone())));
                Listed { of, library, tags, known }
            }),
        };
        let answer = listed.map(|listed| {
            let tags = &listed.tags;
            let total = tags.len();
            let here = |a: &str| self.level_tags.contains_key(a);
            let view = if let (Some(book), Some(known)) = (&book, &listed.known) {
                View::Objects(objects::Outline::build(book, known.clone(), &tk.text, here, &home.recent_objects))
            } else {
                match query["text"].as_str() {
                    // As a tree the words keep the matches in folder order.
                    Some(text) if home.search_tree && !home.by_type && !changed => {
                        View::Tree(Tree::build(&ranked(tags, text, |_| false)), Some(total))
                    }
                    Some(text) => View::Search { tags: ranked(tags, text, here), total },
                    None if changed => View::Search { tags: tags.to_vec(), total },
                    None if home.by_type => View::Tree(Tree::build(&by_type(tags)), None),
                    None => View::Tree(Tree::build(tags.iter()), None),
                }
            };
            self.listed = Some(listed);
            view
        });
        #[cfg(feature = "native")]
        {
            app.frame.library_found = answer.as_ref().ok().and_then(|view| view.found(&self.text, began.elapsed()));
        }
        self.read = Some((query, answer));
    }

    /// Every tag of `scope` that passes the filters: `own` where it was
    /// read already.
    #[allow(clippy::too_many_arguments)]
    fn list_again(
        &self,
        app: &mut App,
        home: &TagsHome,
        tk: &Tokens,
        scope: LibraryScope,
        index: Option<&crate::app::graph::Index>,
        query: &Value,
        mut own: Option<Vec<Tag>>,
    ) -> Result<Vec<Tag>, String> {
        #[cfg(not(feature = "native"))]
        let _ = &app;
        let by_maps = !home.maps.is_empty() || !tk.maps.is_empty();
        let tag_type = query["type"].as_str();
        match scope {
            LibraryScope::Changed => own = Some(self.changed.clone()),
            LibraryScope::Scenario => {
                let mut tags: Vec<Tag> = self.level_tags.keys().cloned().filter_map(tag_at).collect();
                tags.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.group.cmp(&b.group)));
                own = Some(tags);
            }
            #[cfg(feature = "native")]
            LibraryScope::Everything if home.objects => {
                own = app.index_now().map(|ix| ix.object_keys(query["origin"].as_str()).map(|key| Tag {
                    address: Address::tag(key).to_string(),
                    group: kinds::normalise_group(&tags::defs::fourcc_text(key.group)),
                    path: key.path.clone(),
                }).collect());
            }
            #[cfg(not(feature = "native"))]
            LibraryScope::Everything => own = index.map(every_map::listed),
            _ => {}
        }
        let tags: Result<Vec<Tag>, String> = match own {
            Some(mut tags) => {
                tags.retain(|t| tag_type.is_none_or(|ty| ty.starts_with(NodeType::of_group(&t.group).mark)));
                Ok(tags)
            }
            #[cfg(not(feature = "native"))]
            None => Err("The tags of every level are not read yet".to_owned()),
            #[cfg(feature = "native")]
            None => crate::api::bench::library_tags(app, None, tag_type, query["origin"].as_str())
                .map(|rows| rows.into_iter().map(|r| Tag { path: r.path, group: kinds::normalise_group(&r.group), address: r.address }).collect()),
        };
        let kept = |t: &Tag| {
            if tk.group.as_deref().is_some_and(|g| !has_group(&t.group, g)) {
                return false;
            }
            if !by_maps {
                return true;
            }
            let held = Address::parse(&t.address).ok().and_then(|a| index?.reach(&a)).unwrap_or_default();
            tk.maps.iter().all(|m| held.iter().any(|h| h.eq_ignore_ascii_case(m)))
                && (home.maps.is_empty() || map_filter(&held, &home.maps, home.shared))
        };
        tags.map(|tags| tags.into_iter().filter(kept).collect())
    }

    /// Why the art bible list beside shows no row, if it shows none.
    #[cfg(feature = "native")]
    pub(super) fn bible_empty(&self) -> Option<&'static str> {
        self.bible_state.empty
    }

    /// The tag library as the list finds it: listed, missing, building or
    /// failed (`app::tags_side::Library`).
    #[cfg(feature = "native")]
    pub(super) fn library(&self) -> crate::app::tags_side::Library<'_> {
        crate::app::tags_side::Library::of(match &self.read {
            Some((_, Err(e))) => Some(e.as_str()),
            _ => None,
        })
    }

    /// The tag selected in the tree.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Whether the folder at `path` is open as the tree draws it.
    pub fn is_open(&self, path: &str) -> bool {
        if let Some((_, Ok(View::Objects(out)))) = &self.read && let Some(open) = out.filtered(path) {
            return open;
        }
        self.folds.is_open(path)
    }

    fn query(&self, home: &TagsHome) -> Value {
        let mut q = json!({});
        let tk = tokens(&self.text);
        if !tk.text.is_empty() {
            q["text"] = json!(tk.text);
        }
        if let Some(group) = &tk.group {
            q["group"] = json!(group);
        }
        if !tk.maps.is_empty() {
            q["token_maps"] = json!(tk.maps);
        }
        if !home.maps.is_empty() {
            q["maps"] = json!(home.maps);
            q["shared"] = json!(home.shared);
        }
        q["by_type"] = json!(home.by_type);
        q["objects"] = json!(home.objects);
        q["search_tree"] = json!(home.search_tree);
        if self.ty > 0 {
            q["type"] = json!(TYPES[self.ty].0);
        }
        if self.origin > 0 {
            q["origin"] = json!(ORIGINS[self.origin].0);
        }
        q
    }

    /// The tag in front of the chain is the one selected, once a frame
    /// whether or not the tree is drawn: a level's scenario, a link, a hop.
    pub fn follow(&mut self, app: &App) {
        if let Some(a @ Address::Tag { .. }) = app.frame.chain.current().map(|l| &l.address)
            && self.front_seen.as_deref() != Some(a.to_string().as_str())
        {
            self.select(a);
        }
    }

    /// Something else is selected in the level: open the folders of its
    /// tag and mark it, where the list is of the level's tags.
    fn follow_placed(&mut self, app: &App) {
        let now = app.session.selection();
        if now == self.placed_seen {
            return;
        }
        let of = now.last().and_then(|&(kind, n)| {
            let placed = app.session.scenario()?.object_tag(kind, n).filter(|r| !r.is_none())?;
            app.tags.tag(placed.id)
        });
        if let Some(tag) = of {
            let address = address_of(tag);
            self.folds.reveal(tag_tree::folders_of(&tag.name));
            self.reveal = Some(address.clone());
            self.selected = Some(address);
        }
        self.placed_seen = now;
    }

    /// Select a tag and open its folders: what a hop to it does.
    pub fn select(&mut self, a: &Address) {
        let address = a.to_string();
        if let Address::Tag { key, .. } = a {
            self.folds.reveal(tag_tree::folders_of(&key.path));
        }
        self.front_seen = Some(address.clone());
        self.reveal = Some(address.clone());
        self.selected = Some(address);
    }
}

/// Changes with the level the tags are of.
fn level_rev(app: &App) -> u64 {
    #[cfg(feature = "native")]
    return app.session.world_rev();
    // The browser lists a map's tags before its level is read.
    #[cfg(not(feature = "native"))]
    app.level
}

/// The address the library lists `t` by.
fn address_of(t: &crate::app::tag_doc::TagEntry) -> String {
    format!("tag:{}:{}", tags::defs::fourcc_text(t.group), t.name)
}

/// The tag at `address`; nothing for an address of another kind.
fn tag_at(address: String) -> Option<Tag> {
    let Address::Tag { key, .. } = Address::parse(&address).ok()? else { return None };
    let group = kinds::normalise_group(&tags::defs::fourcc_text(key.group));
    Some(Tag { path: key.path, group, address })
}

/// The query box read for its tokens: `bipd:` keeps one tag group,
/// `map:name` keeps the tags a map holds (it may repeat), the rest is the
/// name search.
#[derive(Debug, Default, PartialEq)]
struct Tokens {
    text: String,
    group: Option<String>,
    maps: Vec<String>,
}

fn tokens(query: &str) -> Tokens {
    let mut out = Tokens::default();
    let mut words = Vec::new();
    for word in without_h2(query) {
        // A pasted `tag:group:path` address reads as `group:path`.
        let word = word.strip_prefix("tag:").unwrap_or(word);
        match word.split_once(':') {
            Some((key, value)) if key.eq_ignore_ascii_case("map") => {
                if !value.is_empty() {
                    out.maps.push(value.to_owned());
                }
            }
            Some((key, value)) if (3..=4).contains(&key.chars().count()) && !value.contains(':') => {
                out.group = Some(key.to_ascii_lowercase());
                if !value.is_empty() {
                    words.push(value);
                }
            }
            _ => words.push(word),
        }
    }
    out.text = words.join(" ");
    out
}

/// The query's words without `halo 2` or `h2`: every tag here is Halo 2's,
/// so the game narrows nothing. Another game's name stays, and matches none.
fn without_h2(query: &str) -> Vec<&str> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut out = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        if words[i].eq_ignore_ascii_case("h2") {
            i += 1;
        } else if words[i].eq_ignore_ascii_case("halo") && words.get(i + 1) == Some(&"2") {
            i += 2;
        } else {
            out.push(words[i]);
            i += 1;
        }
    }
    out
}

/// Whether a tag's group is the one a `bipd:` token names.
fn has_group(tag_group: &str, wanted: &str) -> bool {
    tag_group.trim().eq_ignore_ascii_case(wanted.trim())
}

/// What New tag opens with from the tree: the selected tag's folder and
/// type, else the type a `bipd:` search token names. The package is the
/// page in front's ([`super::new_tag::open_with`]).
#[cfg(feature = "native")]
fn new_tag_context(selected: Option<&str>, group: Option<&str>) -> crate::app::assets::NewTagContext {
    let mut context = selected.map(crate::app::assets::NewTagContext::of_tag).unwrap_or_default();
    if context.group.is_none() {
        context.group = group.and_then(tags::defs::parse_fourcc);
    }
    context
}

/// The Map filter: `shared` keeps a tag every picked map holds, otherwise
/// only a tag the picked maps hold and no other map does.
fn map_filter(held: &[String], picked: &[String], shared: bool) -> bool {
    if shared {
        picked.iter().all(|m| held.iter().any(|h| h.eq_ignore_ascii_case(m)))
    } else {
        !held.is_empty() && held.iter().all(|h| picked.iter().any(|m| m.eq_ignore_ascii_case(h)))
    }
}

/// The tags re-rooted under their type's folder, flat beneath it: View by Type.
/// A named type's folder is `Biped  bipd` (the word, two spaces, the code);
/// a type with no word is its lower-case code alone.
fn by_type(tags: &[Tag]) -> Vec<Tag> {
    tags.iter()
        .map(|t| {
            let code = group_code(&t.group);
            let label = kinds::group_label(code);
            let folder = match kinds::group_word(code) {
                Some(word) => format!("{word}  {}", kinds::group_code_text(code)),
                None => label,
            }
            .replace(['\\', '/'], " ");
            let name = t.path.rsplit(['\\', '/']).next().unwrap_or(&t.path);
            Tag { path: format!("{folder}\\{name}"), group: t.group.clone(), address: t.address.clone() }
        })
        .collect()
}

/// The words a class answers to in a search, in lower case.
struct ClassWords {
    /// Its mark's word (`model`).
    ty: String,
    /// Its own word (`biped`).
    kind: String,
    extension: &'static str,
    /// Its code (`bipd`).
    group: String,
    /// The level holds things of this class, so its tag is what a name of
    /// one is most often typed for.
    placed: bool,
}

impl ClassWords {
    fn of(group: &str) -> Self {
        let code = group_code(group);
        Self {
            ty: NodeType::of_group(group).name.to_ascii_lowercase(),
            kind: kinds::group_word(code).unwrap_or("").to_ascii_lowercase(),
            extension: kinds::extension_known(code).unwrap_or(""),
            group: group.to_ascii_lowercase(),
            placed: matches!(&code.0, b"weap" | b"vehi" | b"bipd" | b"eqip" | b"scen" | b"mach" | b"ctrl" | b"bloc" | b"crea"),
        }
    }
}

/// Whether `name` starts with `words`, a space standing for the `_` of a
/// tag's name: `battle rifle` is `battle_rifle`.
fn begins(name: &str, words: &str) -> bool {
    name.len() >= words.len() && name.bytes().zip(words.bytes()).all(|(n, w)| n == w || n == b'_' && w == b' ')
}

/// Exact names lead, then exact paths and name prefixes; among equals a tag
/// of the named type, then words in more specific parts of the path, then a
/// tag the open level holds (`here`), then one of a thing a level places.
/// Type words (`bitmap`, `vehi`) are not part of the name, and a pasted
/// `path.vehicle` names its type.
fn ranked(tags: &[Tag], query: &str, here: impl Fn(&str) -> bool) -> Vec<Tag> {
    ranked_at(tags, query, here).into_iter().map(|at| tags[at].clone()).collect()
}

/// [`ranked`], by their places in `tags`.
fn ranked_at(tags: &[Tag], query: &str, here: impl Fn(&str) -> bool) -> Vec<usize> {
    let query = query.trim().to_ascii_lowercase().replace('/', "\\");
    let mut words: Vec<&str> = query.split_whitespace().collect();
    // A class is read once, not once a tag.
    let mut classes: HashMap<&str, ClassWords> = HashMap::new();
    for tag in tags {
        if !classes.contains_key(tag.group.as_str()) {
            classes.insert(&tag.group, ClassWords::of(&tag.group));
        }
    }
    // Only an extension some searched tag has: a dot may be part of a name.
    let mut typed = Vec::new();
    for word in &mut words {
        if let Some((path, ext)) = word.rsplit_once('.')
            && !ext.is_empty()
            && classes.values().any(|class| class.extension == ext)
        {
            typed.push(ext);
            *word = path;
        }
    }
    let every_word = words.join(" ");
    let mut path = String::new();
    let mut hits = Vec::new();
    for (at, tag) in tags.iter().enumerate() {
        let class = &classes[tag.group.as_str()];
        if typed.iter().any(|t| *t != class.extension) {
            continue;
        }
        path.clear();
        path.push_str(&tag.path);
        path.make_ascii_lowercase();
        if path.contains('/') {
            path = path.replace('/', "\\");
        }
        let name = path.rsplit('\\').next().unwrap_or(&path);
        let is_type = |word: &str| word == class.group.trim() || word == class.kind || word == class.ty || word == class.extension;
        let weigh = |word: &str| {
            Some(if name.starts_with(word) {
                4
            } else if name.contains(word) {
                3
            } else if path.contains(word) {
                2
            } else if is_type(word) || class.ty.contains(word) || class.kind.contains(word) || class.group.contains(word) {
                1
            } else {
                return None;
            })
        };
        let Some(weight) = words.iter().map(|word| weigh(word)).sum::<Option<i32>>() else { continue };
        let of_type = words.iter().any(|word| is_type(word));
        let naming = words.iter().copied().filter(|word| !is_type(word)).collect::<Vec<_>>().join(" ");
        let naming = if naming.is_empty() { every_word.as_str() } else { naming.as_str() };
        let begins = begins(name, naming);
        let priority = match (begins && name.len() == naming.len(), path == naming) {
            (true, _) => 3,
            (_, true) => 2,
            _ => i32::from(begins),
        };
        hits.push(((priority, of_type, weight, here(&tag.address), class.placed), at));
    }
    hits.sort_by(|(a, x), (b, y)| {
        let (x, y) = (&tags[*x], &tags[*y]);
        b.cmp(a).then_with(|| x.path.cmp(&y.path)).then_with(|| x.group.cmp(&y.group))
    });
    hits.into_iter().map(|(_, at)| at).collect()
}

/// Drop the source level and resource suffix. References resolve by class
/// and path in the destination document.
fn copy_path(address: &str) -> Option<Action> {
    use crate::app::interact::{ClipAction, Source};
    let Address::Tag { key, .. } = Address::parse(address).ok()? else { return None };
    Some(Action::Clipboard(ClipAction::Copy(Source::Tag(Address::tag(&key).to_string()))))
}

/// The Library pane's tools, search and tag list.
pub(in crate::ui) fn pane(
    ui: &Ui, app: &mut App, st: &mut LibraryUi, actions: &mut Vec<Action>, gpu: &mut Gpu<'_>, pictures: &mut MapListUi,
) {
    st.read_marks(app, ui.is_mouse_down(MouseButton::Left));
    if let Some(query) = app.frame.library.search.take() {
        st.choose_objects(app, false);
        st.text = query;
    }
    let objects = app.frame.tags_home.objects;
    st.choose_objects(app, objects);
    if let Some(words) = app.frame.library_find.take() {
        st.text = words;
        st.read = None;
    }
    let focus = std::mem::take(&mut app.frame.library.focus);
    let mut dock = Dock::new(ui, Area::here(ui, ui.content_region_avail()));
    dock.search(|bar| {
        if objects {
            let tip = Tip::new("Search objects", "Find an object or a part. Clearing the search restores the branches you opened.");
            if focus { ui.set_keyboard_focus_here(); }
            field::search(ui, "library-text-here", tip, &tag_explorer::hint(whose(app.library_scope())), &mut st.text, bar.width());
        } else {
            tag_explorer::search(ui, whose(app.library_scope()), &mut st.text, focus, bar.width());
        }
    });
    let scope = app.library_scope();
    dock.fill(|_| list(ui, app, st, scope, actions, gpu, pictures));
}

/// Whose tags a search looks through, in the words of its field.
fn whose(scope: LibraryScope) -> &'static str {
    match scope {
        LibraryScope::Everything => "Search all levels",
        LibraryScope::Scenario => "Search this level",
        LibraryScope::Changed => "Search changed tags",
        LibraryScope::Favourites => "Search favourites",
    }
}

/// The list leaves out some tags of its scope.
pub(super) fn narrowed(app: &App, st: &LibraryUi) -> bool {
    st.ty > 0 || st.origin > 0 || !app.frame.tags_home.maps.is_empty()
}

/// The list of levels, which takes the place of the filter's menu once it
/// was asked for there. Whether it is open.
pub(super) fn levels_open(ui: &Ui, app: &mut App, st: &mut LibraryUi) -> bool {
    if std::mem::take(&mut st.levels_ask) {
        menu::open_below(ui, LEVELS, false);
    }
    let Some(_list) = menu::popup(ui, LEVELS) else { return false };
    let index = app.index_now();
    let mut levels: Vec<_> = index.iter().flat_map(|ix| ix.maps.keys()).map(|m| (app.name_of_map(m), m.clone())).collect();
    levels.sort_by_cached_key(|(name, _)| name.to_lowercase());
    by_level(ui, &mut st.level_words, &mut app.frame.tags_home, &levels);
    true
}

/// The filter's rows for tags.
pub(super) fn filter_rows(ui: &Ui, app: &mut App, st: &mut LibraryUi, _actions: &mut Vec<Action>) {
    #[cfg(feature = "native")]
    new_tool(ui, app, st, _actions);
    let searching = !tokens(&st.text).text.is_empty();
    filters(ui, app, st, searching);
}

/// Keep the New tool's press, hold and keyboard choices together.
#[cfg(feature = "native")]
fn new_tool(ui: &Ui, app: &mut App, st: &LibraryUi, actions: &mut Vec<Action>) {
    super::kit::bar::word(ui, "New tag");
    let hit = Tool::new("library-new", Icon::New, "New tag", "Makes a tag, beside the one picked. Hold it, or press Down, for everything else there is to make")
        .more()
        .answer(ui);
    if hit == Some(ToolHit::Run) {
        ui.close_current_popup();
        let tk = tokens(&st.text);
        let context = new_tag_context(st.selected.as_deref(), tk.group.as_deref());
        super::new_tag::open_with(app, crate::app::assets::NewTagScope::Repository, context);
    }
    button::fly_out(ui, "library-new-kinds", hit == Some(ToolHit::More), || new_rows(ui, app, actions));
}

/// Every kind there is to make: the rows of File > New.
#[cfg(feature = "native")]
fn new_rows(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    for d in catalogue::CATALOGUE.iter().filter(|d| d.menu == Menu::File && d.group == "New") {
        let off = catalogue::off(app, d);
        let row = MenuRow::new(d.id, d.label).does(d.explain).key(super::native_menu::bound(d));
        if row.off(off.as_deref()).show(ui) {
            match d.run {
                Run::Window(item) => app.window_menus.queued.push(item),
                _ => actions.extend(catalogue::action(app, d)),
            }
        }
    }
}

/// The tags of `scope` that fit the search. A click shows one, a double
/// click or Return keeps its tab.
fn list(ui: &Ui, app: &mut App, st: &mut LibraryUi, scope: LibraryScope, actions: &mut Vec<Action>, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    st.follow(app);
    if scope == LibraryScope::Scenario {
        st.follow_placed(app);
    }
    if std::mem::take(&mut app.frame.tags_show_all) {
        st.show_all(app);
    }
    #[cfg(feature = "native")]
    if !st.objects_active && let Some(game) = converted::game(&st.text) {
        st.read = None;
        st.converted.draw(ui, app, &st.text, game);
        return;
    }
    #[cfg(feature = "native")]
    {
        st.converted = Default::default();
    }
    #[cfg(feature = "native")]
    let reading = reading_bar(ui, app);
    #[cfg(feature = "native")]
    let scope = if scope == LibraryScope::Everything && level_stands_in(ui, app, reading, actions) { LibraryScope::Scenario } else { scope };
    let index = app.index_now();
    #[cfg(not(feature = "native"))]
    if scope == LibraryScope::Everything && index.is_none() {
        st.read = None;
        return every_map::waiting(ui, app);
    }
    let tk = tokens(&st.text);
    let home = app.frame.tags_home.clone();
    // Words list the ranked matches flat; as a tree (In folders) they
    // filter the tree in folder order.
    st.folds.set_filter(if !home.objects && !home.by_type && home.search_tree { &tk.text } else { "" });
    st.answer(app, &home, &tk, scope, index.as_deref());

    if let Some(told) = st.told(&home) && tag_explorer::narrowed(ui, &told) {
        st.show_all(app);
    }
    let height = tag_explorer::list_height(ui);
    #[cfg(not(feature = "native"))]
    let (away, height) = {
        let room = Area::here(ui, [ui.content_region_avail()[0], height]);
        let mut dock = Dock::new(ui, room);
        let away = every_map::away(app, st).filter(|_| scope == LibraryScope::Everything)
            .map(|levels| (levels, dock.cut(super::kit::layout::Edge::Bottom, Len::Is(size::form_row()))));
        (away, dock.rest().height())
    };
    let asked = match &st.read {
        None => return,
        Some((_, Err(why))) => {
            let why = why.clone();
            #[cfg(feature = "native")]
            return if !reading { failed(ui, app, &why, actions) };
            #[cfg(not(feature = "native"))]
            return feedback::explain(ui, Level::Warning, &why, ui.content_region_avail()[0]);
        }
        Some((_, Ok(View::Reading))) => return objects::reading(ui),
        Some((_, Ok(View::Objects(_)))) => objects::draw(ui, app, st, height, gpu, pictures),
        Some((_, Ok(View::Search { .. }))) => results(ui, app, st, height),
        Some((_, Ok(View::Tree(..)))) => tree(ui, app, st, &home, height),
    };
    actions.extend(asked.link);
    #[cfg(not(feature = "native"))]
    if let Some((levels, foot)) = away {
        foot.draw(ui, |_| every_map::foot(ui, app, st, &levels));
    }
    let mut opened = asked.opened;
    if let Some((address, ask)) = asked.menu
        && row_menu::run(ui, app, st, &address, ask, actions)
    {
        opened = Some(address);
    }
    let keep = opened.is_some();
    if let Some(address) = opened.or(asked.picked) {
        if keep && let Some((_, Ok(View::Objects(out)))) = &st.read && out.is_object(&address) {
            app.frame.tags_home.remember_object(&address);
        }
        // The page has one map's tags: another's are a level away.
        #[cfg(not(feature = "native"))]
        if scope == LibraryScope::Everything && !st.level_tags.contains_key(&address) {
            if keep {
                every_map::open(app, &address);
            }
            st.selected = Some(address);
            return;
        }
        pick_tag(app, &address, None, st.level_tags.get(&address).copied(), keep, ui.io().key_alt() || st.show_uses);
        st.selected = Some(address);
    }
}

const LEVELS: &str = "##library-levels";

/// The rows of the filter's menu: how the tags are arranged, and the
/// classes and origins that show.
fn filters(ui: &Ui, app: &mut App, st: &mut LibraryUi, searching: bool) {
    let changed = matches!(app.library_scope(), LibraryScope::Changed | LibraryScope::Favourites);
    let home = &mut app.frame.tags_home;
    menu::group(ui, "Arrange");
    if searching || changed {
        // A search lists its matches flat, or in the folder tree.
        let tree = home.search_tree && !home.by_type;
        for (id, words, does, on) in [
            ("library-as-list", "As a list", "The matches, the best first", false),
            ("library-as-tree", "In folders", "The matches in the folders they are in", true),
        ] {
            if MenuRow::new(id, words).does(does).radio(!home.objects && tree == on).off((changed && on).then_some("The changed tags are a list")).show(ui) {
                home.objects = false;
                (home.search_tree, home.by_type) = (on, false);
            }
        }
    } else {
        for (id, words, does, on) in [
            ("library-by-path", "By folder", "The tags in the folders of their paths", false),
            ("library-by-type", "By class", "The tags under their classes", true),
        ] {
            if MenuRow::new(id, words).does(does).radio(!home.objects && home.by_type == on).show(ui) {
                home.objects = false;
                home.by_type = on;
            }
        }
    }
    menu::rule(ui);
    menu::group(ui, "Classes");
    for (i, (_, words)) in TYPES.iter().enumerate() {
        if MenuRow::new(&format!("library-type-{i}"), words).does("Lists only these").radio(st.ty == i).show(ui) {
            st.ty = i;
        }
    }
    menu::rule(ui);
    #[cfg(feature = "native")]
    menu::group(ui, "From");
    let off = changed.then_some("The changed tags are listed wherever they are from");
    #[cfg(feature = "native")]
    for (i, (_, words)) in ORIGINS.iter().enumerate() {
        if MenuRow::new(&format!("library-origin-{i}"), words).does("Lists only these").radio(st.origin == i).off(off).show(ui) {
            st.origin = i;
        }
    }
    #[cfg(feature = "native")]
    for (words, prefix) in [("Halo 1 converted", "h1"), ("Halo 3 converted", "h3")] {
        if MenuRow::new(&format!("library-origin-{prefix}"), words).does("Searches the tags converted from that game").show(ui) {
            st.text = format!("{prefix} {}", st.text);
        }
    }
    menu::rule(ui);
    let row = MenuRow::new("library-levels", "Tags of chosen levels\u{2026}").does("Lists only the tags some levels hold").icon(Icon::Level);
    st.levels_ask |= row.off(off).show(ui);
    menu::rule(ui);
    let off = st.selected.is_none().then_some("Open or pick a tag first");
    let row = MenuRow::new("library-reveal", "Go to the open tag").does("Shows it in the tree of every level's tags, its folders open");
    if row.icon(Icon::FolderOpen).off(off).show(ui)
        && let Some(address) = st.selected.as_deref().and_then(|a| Address::parse(a).ok())
    {
        st.text.clear();
        st.select(&address);
        home.by_type = false;
        home.maps.clear();
        (st.ty, st.origin) = (0, 0);
        let scope = if home.objects && st.level_tags.contains_key(&address.to_string()) && app.frame.library.scope != LibraryScope::Everything {
            LibraryScope::Scenario
        } else { LibraryScope::Everything };
        app.set_library_scope(scope);
    }
    if MenuRow::new("library-refresh", "Read the tags again").does("For tags changed outside the app").icon(Icon::Refresh).show(ui) {
        st.read = None;
        st.listed = None;
        st.level_rev = None;
        app.objects = Default::default();
        #[cfg(feature = "native")]
        { st.package_marks = None; }
    }
}

/// The levels to list the tags of, each by its name and its map file, found
/// by either.
fn by_level(ui: &Ui, find: &mut String, home: &mut TagsHome, levels: &[(String, String)]) {
    let width = size::LEFT.0;
    const ROWS: usize = 14;
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    field::search(ui, "tag-levels-find", Tip::new("Find a level", "Words of the level's name, or its map file's"), "Find a level", find, width);
    for (id, words, does, shared) in [
        ("library-only-in", "No other level has them", "Tags the chosen levels hold and no other does", false),
        ("library-shared-by", "Each of them has them", "Tags every chosen level holds", true),
    ] {
        if MenuRow::new(id, words).does(does).radio(home.shared == shared).show(ui) {
            home.shared = shared;
        }
    }
    menu::rule(ui);
    let wanted = find.trim().to_lowercase();
    let shown: Vec<&(String, String)> = levels.iter().filter(|(name, map)| name.to_lowercase().contains(&wanted) || map.to_lowercase().contains(&wanted)).collect();
    if shown.is_empty() {
        menu::group(ui, if levels.is_empty() { "The levels are not read yet" } else { "No level matches" });
        return;
    }
    let list = Area::here(ui, [width, shown.len().min(ROWS) as f32 * size::dialog_row()]);
    list.scroll(ui, "##tag-levels", |column| column.put(|_| {
        for (name, level) in shown {
            let on = home.maps.contains(level);
            let does = format!("Lists the tags this level holds. Map file: {level}");
            if MenuRow::new(&format!("library-level-{level}"), name).does(&does).check(on).show(ui) {
                if on {
                    home.maps.retain(|m| m != level);
                } else {
                    home.maps.push(level.clone());
                }
            }
        }
    }));
}

/// How far the disc is read, over the tags already listed. A press opens
/// the page that shows it. Whether it is being read.
#[cfg(feature = "native")]
fn reading_bar(ui: &Ui, app: &mut App) -> bool {
    use crate::app::getting_ready::Stage;
    let Some(reading) = app.reading() else { return false };
    let words = if reading.both && reading.stage == Stage::Tags { "Listing tags" } else { "Reading levels" };
    let amount = if reading.of == 0 { String::new() } else { format!("{} of {}", reading.done, reading.of) };
    let tip = Tip::new(words, "Shows each level as it is read");
    if feedback::pane_work(ui, "library-reading", words, &amount, reading.share(), &tip) {
        app.show_getting_ready();
    }
    true
}

/// Whether the open level's tags are listed in place of every level's:
/// while those are read, and where there is no library of them, which can
/// be set up from here. They are there at once, so a tag can be looked for
/// before the disc is read.
#[cfg(feature = "native")]
fn level_stands_in(ui: &Ui, app: &mut App, reading: bool, actions: &mut Vec<Action>) -> bool {
    // A list narrowed to some levels needs to know what each holds.
    if !app.session.is_open() || app.tags.tags().is_empty() || !app.frame.tags_home.maps.is_empty() || app.index_now().is_some() {
        return false;
    }
    // Asking for the library is what has it read.
    if app.index().is_ok() || app.index_error().is_some() {
        return false;
    }
    if !reading && app.index_status()["state"] == "none" {
        let tip = Tip::new(crate::app::tags_side::SET_UP_LIBRARY, "These are the open level's tags. The library adds every other level's");
        if super::kit::start::Link::new("tags-setup", Icon::Package, tip).show(ui, ui.content_region_avail()[0]) {
            app.frame.home_extract = true;
            actions.push(Action::ShowHome);
        }
    }
    true
}

/// The library cannot be listed: what is wrong and what to do about it.
#[cfg(feature = "native")]
fn failed(ui: &Ui, app: &mut App, why: &str, actions: &mut Vec<Action>) {
    use crate::app::tags_side::{EmptyAction, Library, TagsEmpty};
    let state = TagsEmpty::of(Library::of(Some(why)));
    let options = state.actions();
    let labels: Vec<_> = options.iter().map(|(label, _)| label.as_str()).collect();
    let pressed = super::kit::feedback::empty_state_actions(
        ui, "", &state.title(), &state.hint(false), &labels, Some(ui.content_region_avail()[1]),
    );
    match pressed.map(|i| options[i].1) {
        Some(EmptyAction::SetUpLibrary) => {
            app.frame.home_extract = true;
            actions.push(Action::ShowHome);
        }
        None => {}
    }
}

/// What was asked of the rows: a tag to show, and one to open and keep.
#[derive(Default)]
struct Asked {
    link: Option<Action>,
    /// Clicked: shown.
    picked: Option<String>,
    /// Double clicked, or Return: kept.
    opened: Option<String>,
    /// Picked in its menu.
    menu: Option<(String, row_menu::Do)>,
}

/// The matches, the best first.
fn results(ui: &Ui, app: &mut App, st: &mut LibraryUi, height: f32) -> Asked {
    let Some((_, Ok(View::Search { tags, .. }))) = &st.read else { return Asked::default() };
    let mut cursor = st.selected.as_ref().and_then(|address| tags.iter().position(|tag| tag.address == *address));
    let mut moved = false;
    // Up, Down and Return go through the matches from the search too;
    // while the keyboard steers the rows they are the rows' own.
    let keyed = ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS) && (ui.io().want_text_input() || !keys::steering());
    if keyed && let Some(i) = super::interact::result_step(ui, cursor, tags.len(), (height / size::ROW) as usize)
        .or_else(|| keys::jump(ui, tags.iter().map(|t| t.path.rsplit(['/', '\\']).next().unwrap_or("")), cursor))
    {
        cursor = Some(i);
        st.selected = Some(tags[i].address.clone());
        st.keyboard = true;
        moved = true;
    }
    st.copy_from = cursor.map(|i| tags[i].address.clone());
    if ui.io().mouse_delta() != [0.0, 0.0] {
        st.keyboard = false;
    }
    let inside = app.frame.library.inside;
    let mut asked = Asked::default();
    let mut on_it = None;
    row::Rows::default().scroll(ui, "##library-results-here", [0.0, height], || {
        if tags.is_empty() {
            row::group(ui, "No tags match");
        }
        let folder_width = solve(&[Len::Part { share: 0.4, least: 0.0, most: f32::INFINITY }], ui.content_region_avail()[0], 0.0)[0].1;
        let mut clipper = ListClipper::new(tags.len()).items_height(size::ROW).begin(ui);
        if let (true, Some(at)) = (moved, cursor) {
            clipper.include_item_by_index(at);
        }
        for i in clipper.iter() {
            let tag = &tags[i];
            let group = group_code(&tag.group);
            let (dim, mark) = edit_mark(app, st.level_tags.get(&tag.address).copied(), st.package_mark(&tag.address));
            let path = content::package::short_path(&tag.path);
            let (folder, name) = path.rsplit_once(['\\', '/']).unwrap_or(("", path));
            let folder = end_of(ui, folder, folder_width);
            let on = cursor == Some(i);
            let (id, name) = (format!("library-result-{}", tag.address), kinds::file_name(name, group));
            let shipped = st.shipped_by(&tag.address).filter(|_| mark.is_none());
            let row = Row::new(&id, &name).list().tag(group, &tag.path).note(shipped.unwrap_or(&folder)).selected(on, inside);
            let hit = row.changed(mark.is_some()).dim(dim).show(ui);
            if hit.at.focused || hit.at.asks_menu(ui) || hit.clicked {
                on_it = Some(tag.address.clone());
            }
            if let Some(ask) = row_menu::show(ui, app, &hit.at, &tag.address, st.level_tags.get(&tag.address).copied()) {
                asked.menu = Some((tag.address.clone(), ask));
            }
            // A tag drags to a reference field, the viewport or a palette.
            carried(ui, &hit.at, &name, tag.group.as_str(), &tag.address);
            if let Some(link) = link_target(ui, app, &hit.at, &tag.address) {
                asked.link = Some(link);
            }
            row_peek(ui, app, &tag.address, mark, shipped);
            if on && st.keyboard {
                keyboard_peek(ui, &tag.address);
            }
            if on && moved {
                ui.set_scroll_here_y(0.5);
            }
            if hit.opened {
                asked.opened = Some(tag.address.clone());
            } else if hit.clicked {
                asked.picked = Some(tag.address.clone());
            }
        }
    });
    if on_it.is_some() {
        st.selected.clone_from(&on_it);
        st.copy_from = on_it;
    }
    if keyed && ui.is_key_pressed(Key::Enter) {
        asked.opened = asked.opened.or_else(|| cursor.or((!tags.is_empty()).then_some(0)).map(|i| tags[i].address.clone()));
    }
    asked
}

/// The end of a folder's path that fits `room`: `...\weapons\rifle`.
fn end_of(ui: &Ui, path: &str, room: f32) -> String {
    let fits = |text: &str| ui.calc_text_size(text)[0] <= room;
    if fits(path) {
        return path.to_owned();
    }
    let mut rest = path;
    while let Some((_, after)) = rest.split_once(['\\', '/']) {
        rest = after;
        let cut = format!("{}\\{rest}", crate::theme::ELLIPSIS);
        if fits(&cut) {
            return cut;
        }
    }
    crate::ui::kit::words::fit(ui, rest, room)
}

/// The tags in their folders.
fn tree(ui: &Ui, app: &mut App, st: &mut LibraryUi, home: &TagsHome, height: f32) -> Asked {
    use super::interact::navigation::{Step, tree_step};
    let Some((view, Ok(View::Tree(tree, _)))) = &st.read else { return Asked::default() };
    if let Some(from) = drag::link_source().filter(|from| from.map.as_deref() == app.link_map()) {
        let doc = app.shown_tags();
        let rev = doc.rev();
        if !st.link_folders.as_ref().is_some_and(|cached| {
            cached.from == from && cached.view == *view && cached.rev == rev && cached.counts.len() == tree.nodes.len()
        }) {
            let allowed: std::collections::HashSet<_> = from.fitting_tags(doc).map(address_of).collect();
            let counts = count_fitting(tree, |address| allowed.contains(address));
            st.link_folders = Some(LinkFolders { from, view: view.clone(), rev, counts });
        }
    } else {
        st.link_folders = None;
    }
    let rows = st.folds.rows(tree);
    let by_type = home.by_type && !st.folds.filtering();
    // Folder selection is also available through tags.side.
    let front = app.side_front();
    let mut folder_on = app.frame.side.settle(front.as_deref()).map(str::to_owned);
    let inside = app.frame.library.inside;
    // Scroll to a tag the chain brought to the front.
    let mut target = st.reveal.take().and_then(|address| tree.position(&rows, &address));
    let (mut asked, mut toggle) = (Asked::default(), None);
    let keyed = inside && !keys::steering() && !ui.is_any_item_active() && !super::interact::text_active(ui)
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
    if keyed {
        let at = rows.iter().position(|row| match &tree.nodes[row.node] {
            Node::Folder { path, .. } => folder_on.as_ref() == Some(path),
            Node::Tag { address, .. } => folder_on.is_none() && st.selected.as_ref() == Some(address),
        });
        let shape = || rows.iter().map(|row| {
            let open = match &tree.nodes[row.node] {
                Node::Folder { path, .. } => Some(st.folds.is_open(path)),
                Node::Tag { .. } => None,
            };
            (row.depth, open)
        }).collect();
        let names = rows.iter().map(|row| match &tree.nodes[row.node] {
            Node::Folder { name, .. } | Node::Tag { name, .. } => name.as_str(),
        });
        let movement = tree_step(ui, at, rows.len(), (height / size::TREE_ROW) as usize, shape)
            .or_else(|| keys::jump(ui, names, at).map(Step::Move));
        if let Some(Step::Move(i)) = movement {
            target = Some(i);
            match &tree.nodes[rows[i].node] {
                Node::Folder { path, .. } => {
                    app.frame.side.pick_folder(path, front.as_deref());
                    folder_on = Some(path.clone());
                }
                Node::Tag { address, .. } => {
                    app.frame.side.clear_folder();
                    folder_on = None;
                    st.selected = Some(address.clone());
                }
            }
        } else if let Some(i) = at {
            let enter = ui.is_key_pressed_with_repeat(Key::Enter, false) || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false);
            match &tree.nodes[rows[i].node] {
                Node::Folder { path, .. } if enter || movement.is_some() => toggle = Some(path.clone()),
                Node::Tag { address, .. } if enter => asked.opened = Some(address.clone()),
                _ => {}
            }
        }
        if folder_on.is_none() && (at.is_some() || movement.is_some()) {
            st.copy_from = st.selected.clone();
        }
    }
    let mut on_it = None;
    row::Rows::default().scroll(ui, "##library-tree-here", [0.0, height], || {
        if let Some(at) = target {
            row::tree::scroll_to(ui, at);
        }
        if rows.is_empty() {
            row::group(ui, if st.folds.filtering() { "No tags match" } else { "No tags" });
        }
        let picked_folder = folder_on.clone();
        let picked_tag = st.selected.clone();
        let metadata: Vec<_> = rows.iter().map(|row| match &tree.nodes[row.node] {
            Node::Folder { path, .. } => (row.depth, Some(st.folds.is_open(path)), picked_folder.as_ref() == Some(path)),
            Node::Tag { address, .. } => (row.depth, None, picked_folder.is_none() && picked_tag.as_ref() == Some(address)),
        }).collect();
        row::tree::clipped(ui, 0..rows.len(), None, |i| metadata[i], |i| {
            let row = rows[i];
            match &tree.nodes[row.node] {
                Node::Folder { name, path, count, .. } => {
                    let fits = st.link_folders.as_ref().map(|counts| counts.counts[row.node]);
                    let count = match fits {
                        Some(0) => String::new(),
                        Some(n) => format!("{} fit", grouped(n)),
                        None => grouped(*count),
                    };
                    // A class's folder is its word, `Biped  bipd`: the code
                    // is in the tooltip.
                    let (words, code) = match name.split_once("  ") {
                        Some(parts) if by_type && row.depth == 0 => parts,
                        _ => (name.as_str(), ""),
                    };
                    let open = st.folds.is_open(path);
                    let id = format!("lib-here-dir-{path}");
                    let icon = if open { Icon::FolderOpen } else { Icon::Folder };
                    let on = folder_on.as_deref() == Some(path.as_str());
                    let hit = Row::new(&id, words).icon(icon).note(&count).tree(row.depth, Some(open)).selected(on, inside).does(code).dim(fits == Some(0)).show(ui);
                    let spring = fits.is_some_and(|n| drag::link_branch(ui, &hit.at, n)) && !open;
                    if hit.at.focused && !on {
                        app.frame.side.pick_folder(path, front.as_deref());
                        folder_on = Some(path.clone());
                    }
                    if hit.clicked || hit.fold.is_some() || spring {
                        toggle = Some(path.clone());
                    }
                }
                Node::Tag { name, group, address } => {
                    let code = group_code(group);
                    let (dim, mark) = edit_mark(app, st.level_tags.get(address).copied(), st.package_mark(address));
                    let id = format!("lib-here-{address}");
                    // The folder of a class says it already.
                    let kind = if by_type { String::new() } else { kinds::group_label(code).to_lowercase() };
                    let on = folder_on.is_none() && st.selected.as_deref() == Some(address.as_str());
                    let shipped = st.shipped_by(address).filter(|_| mark.is_none());
                    let shown = Row::new(&id, name).icon(class::icon(code)).mark_in(weapon_mark::at(address), weapon_mark::NARROW).note(shipped.unwrap_or(&kind)).tree(row.depth, None).selected(on, inside);
                    let hit = shown.changed(mark.is_some()).dim(dim).show(ui);
                    if hit.at.focused || hit.at.asks_menu(ui) || hit.clicked || on && !keys::steering() && folder_on.is_none() {
                        if folder_on.take().is_some() {
                            app.frame.side.clear_folder();
                        }
                        on_it = Some(address.clone());
                    }
                    if let Some(ask) = row_menu::show(ui, app, &hit.at, address, st.level_tags.get(address).copied()) {
                        asked.menu = Some((address.clone(), ask));
                    }
                    carried(ui, &hit.at, &kinds::file_name(name, code), group, address);
                    if let Some(link) = link_target(ui, app, &hit.at, address) {
                        asked.link = Some(link);
                    }
                    row_peek(ui, app, address, mark, shipped);
                    if hit.opened {
                        asked.opened = Some(address.clone());
                    } else if hit.clicked {
                        asked.picked = Some(address.clone());
                    }
                }
            }
        });
    });
    if on_it.is_some() {
        st.selected.clone_from(&on_it);
        st.copy_from = on_it;
    }
    if let Some(path) = toggle {
        st.copy_from = None;
        st.folds.toggle(&path);
        app.frame.side.pick_folder(&path, front.as_deref());
    }
    asked
}

/// A tag's row drags to a field, the World or a package.
fn carried(ui: &Ui, at: &Touch, name: &str, group: &str, address: &str) {
    drag::carry(ui, at, || {
        let code = group_code(group);
        let path = address.splitn(3, ':').nth(2).unwrap_or_default().to_owned();
        Carried {
            what: Cargo::Tag { path, class: tags::defs::fourcc_text(code) },
            name: name.to_owned(),
            icon: class::icon(code),
            picture: None,
            count: 1,
        }
    });
}

fn link_target(ui: &Ui, app: &App, at: &Touch, address: &str) -> Option<Action> {
    if !drag::linking() {
        return None;
    }
    super::interact::link_target(ui, app, at.min, at.max, crate::app::interact::Target::Tag(address.to_owned()))
}

/// Double clicks arrive on the second press, before the row reports a release.
pub(super) fn double_click(ui: &Ui) -> bool {
    ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left)
}

/// Both scopes preview on a click and keep on an explicit open. The
/// current link may already be in front, in which case sync_bench has no
/// new document to open and we must pin the existing preview here.
pub(super) fn pick_tag(app: &mut App, address: &str, map: Option<&str>, id: Option<map::TagId>, keep: bool, fields: bool) {
    use crate::app::frame::TabOpen;
    app.frame.side.clear_folder();
    if keep || fields {
        if let Some(id) = id {
            app.pin_doc(crate::app::Doc::Tag(id));
        }
        app.frame.tab_open = TabOpen::Keep;
    } else {
        app.frame.tab_open = TabOpen::Preview;
    }
    if fields {
        open_fields(app, address, map);
    } else {
        open_editor(app, address, map);
    }
}

/// Whether a tag's name is dim (it cannot be changed here and nothing
/// changes it), and the independent mark of a changed one.
fn edit_mark(app: &App, id: Option<map::TagId>, package: Option<&'static str>) -> (bool, Option<&'static str>) {
    let entry = id.and_then(|id| app.tags.tag(id));
    let writable = entry.is_some_and(|t| t.access == crate::app::tag_doc::Access::Edit);
    let mark = if id.is_some_and(|id| app.tags.is_changed(id)) { Some("Edited") } else { package };
    (!writable && mark.is_none(), mark)
}

/// The row just drawn is under the pointer: it is what Space peeks (a sound
/// auditions instead) and it offers the hover card, with how it is changed.
fn row_peek(ui: &Ui, app: &mut App, raw: &str, mark: Option<&'static str>, shipped: Option<&str>) {
    if !ui.is_item_hovered() {
        return;
    }
    let Ok(a) = Address::parse(raw) else { return };
    let Address::Tag { key, .. } = &a else { return };
    let mark = match (mark, shipped) {
        (Some(mark), _) => format!("{mark} \u{b7} "),
        (None, Some(package)) => format!("Changed by {package}, which comes with the game \u{b7} "),
        (None, None) => String::new(),
    };
    preview::offer(ui, key, &format!("{mark}Click shows it \u{b7} Double click keeps the tab \u{b7} Alt+click for its fields \u{b7} Drag to use it"));
    if !matches!(preview::peek_kind(key.group), preview::PeekKind::Sound { .. }) {
        app.frame.hovered = Some(a);
    }
}

fn keyboard_peek(ui: &Ui, raw: &str) {
    if let Ok(Address::Tag { key, .. }) = Address::parse(raw) {
        preview::offer_keyboard(ui, &key, "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(path: &str) -> Tag {
        Tag { path: path.into(), group: "bitm".into(), address: format!("tag:bitm:{path}") }
    }

    #[test]
    fn new_tag_starts_beside_the_selected_tag_else_on_the_searched_type() {
        let rifle = new_tag_context(Some("tag:weap:objects\\weapons\\rifle"), Some("ligh"));
        assert_eq!(rifle.folder.as_deref(), Some("objects\\weapons\\"));
        assert_eq!(rifle.group, Some(map::FourCC(*b"weap")));
        assert_eq!(rifle.package, None);
        let searched = new_tag_context(None, Some("ligh"));
        assert_eq!((searched.folder, searched.group), (None, Some(map::FourCC(*b"ligh"))));
        // A tag at the root has no folder; a token too short is no type.
        let root = new_tag_context(Some("tag:weap:rifle"), Some("bip"));
        assert_eq!((root.folder, root.group), (None, Some(map::FourCC(*b"weap"))));
        assert_eq!(new_tag_context(None, Some("bip")), Default::default());
    }

    #[test]
    fn encoded_sky_group_has_the_same_glyph_in_the_tree_and_inspector() {
        let sky = map::FourCC(*b"sky ");
        assert_eq!(group_code(&tags::defs::fourcc_text(sky)), sky);
        assert_eq!(group_code("sky"), sky);
        assert_eq!(theme::type_glyph::tag(group_code("invalid")), (theme::icon::FILE, theme::DIM));
        assert_eq!(theme::type_glyph::tag(group_code("sky ")), theme::type_glyph::tag(sky));
    }

    #[test]
    fn writable_and_changed_marks_follow_edit_and_undo() {
        let temp = crate::play::testing::Temp::new("library-tag-marks");
        let (mut app, ..) = crate::app::tag_tests::app(&temp.0);
        let id = crate::app::tag_tests::weap_id();
        assert_eq!(edit_mark(&app, None, None), (true, None));
        assert_eq!(edit_mark(&app, Some(id), None), (false, None));
        let mut library = LibraryUi::default();
        // What the packages in the build change is theirs, not the user's.
        assert_eq!(library.read_marks(&mut app, false), 0);
        let set = app.package_set();
        let theirs = crate::app::assets::shipped_tag_marks(&set);
        assert!(theirs.keys().all(|tag| library.shipped_by(tag).is_some() && library.package_mark(tag).is_none()));
        let edit = crate::app::tag_api::set_field(&app.tags, id, "speed", &json!(3.0)).unwrap();
        app.dispatch(Action::Tag(edit));
        assert_eq!(edit_mark(&app, Some(id), None), (false, Some("Edited")));
        assert_eq!(library.read_marks(&mut app, true), 0, "they wait while the mouse is down");
        assert_eq!(library.read_marks(&mut app, false), 1);
        let home = TagsHome::default();
        library.answer(&mut app, &home, &Tokens::default(), LibraryScope::Changed, None);
        assert_eq!(library.shown(), ["tag:weap:objects\\test\\blaster"], "the Changed scope lists it");
        app.tags.undo().unwrap();
        assert_eq!(edit_mark(&app, Some(id), None), (false, None));
        assert_eq!(library.read_marks(&mut app, false), 0);
        assert_eq!(edit_mark(&app, None, Some("Edited")), (false, Some("Edited")));
    }

    #[test]
    fn query_tokens_split_group_maps_and_name() {
        assert_eq!(tokens("  warthog "), Tokens { text: "warthog".into(), ..Tokens::default() });
        let t = tokens("bipd: elite map:ascension map:Zanzibar");
        assert_eq!(
            t,
            Tokens { text: "elite".into(), group: Some("bipd".into()), maps: vec!["ascension".into(), "Zanzibar".into()] }
        );
        // The name may follow the colon; a path with a colon, and a bare `map:`, are not tokens.
        assert_eq!(tokens("BIPD:elite").group.as_deref(), Some("bipd"));
        assert_eq!(tokens("BIPD:elite").text, "elite");
        assert_eq!(tokens("c:\\a map:"), Tokens { text: "c:\\a".into(), ..Tokens::default() });
        assert_eq!(tokens("a:b:c").text, "a:b:c");
    }

    #[test]
    fn map_filter_only_in_and_shared_by() {
        let held = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let picked = held(&["a", "b"]);
        // Only in: the picked maps hold it and no other does.
        assert!(map_filter(&held(&["a"]), &picked, false));
        assert!(map_filter(&held(&["a", "b"]), &picked, false));
        assert!(!map_filter(&held(&["a", "c"]), &picked, false));
        assert!(!map_filter(&held(&[]), &picked, false));
        // Shared by: every picked map holds it.
        assert!(map_filter(&held(&["a", "b", "c"]), &picked, true));
        assert!(!map_filter(&held(&["a"]), &picked, true));
    }

    #[test]
    fn view_by_type_roots_each_tag_under_its_type() {
        let rows = by_type(&[bitmap("smoke/warthog/icon"), bitmap("fx\\smoke")]);
        assert!(rows[0].path.ends_with("\\icon") && rows[1].path.ends_with("\\smoke"));
        assert_eq!(rows[0].path.split('\\').next(), Some("Bitmap  bitm"));
        assert_eq!(rows[1].path.split('\\').next(), Some("Bitmap  bitm"));
        assert_eq!(rows[0].address, bitmap("smoke/warthog/icon").address);
    }

    #[test]
    fn by_type_folds_cases_and_trailing_spaces_into_one_folder() {
        let tag = |group: &str, name: &str| Tag { path: format!("units\\{name}"), group: group.into(), address: format!("tag:{group}:{name}") };
        let rows = by_type(&[tag("bipd", "elite"), tag("BIPD", "grunt"), tag("bipd ", "marine")]);
        let folders: Vec<&str> = rows.iter().filter_map(|r| r.path.split('\\').next()).collect();
        assert_eq!(folders, ["Biped  bipd", "Biped  bipd", "Biped  bipd"]);
        // A group with no word shows its lower-case code alone.
        let unknown = by_type(&[tag("ZZ  ", "object")]);
        assert_eq!(unknown[0].path.split('\\').next(), Some("zz"));
    }

    #[test]
    fn search_takes_an_upper_case_code_the_word_and_guerilla_extension() {
        let tag = |group: &str, path: &str| Tag { path: path.into(), group: group.into(), address: format!("tag:{group}:{path}") };
        let tags = vec![tag("bipd", "characters\\elite"), tag("weap", "weapons\\rifle")];
        let none = |_: &str| false;
        for query in ["BIPD", "biped", ".biped"] {
            let hits = ranked(&tags, query, none);
            assert_eq!(hits.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), ["characters\\elite"], "{query}");
        }
    }

    #[test]
    fn typing_keeps_the_list_and_a_filter_makes_another() {
        let of = |query: Value| Listed::part(&query);
        let all = of(json!({"scope": "all", "text": "a"}));
        assert_eq!(all, of(json!({"scope": "all", "text": "ab", "search_tree": true, "recent": ["x"]})));
        assert_ne!(all, of(json!({"scope": "all", "type": "B"})));
        let list = Listed { of: all.clone(), library: None, tags: Arc::default(), known: None };
        assert!(list.is_of(&all, None));
        let library = Arc::new(crate::app::graph::Index::default());
        assert!(!list.is_of(&all, Some(&Arc::downgrade(&library))), "a library read since is another list");
    }

    #[test]
    fn counts_group_thousands() {
        assert_eq!([grouped(7), grouped(999), grouped(1000), grouped(25009)], ["7", "999", "1,000", "25,009"]);
    }

    #[test]
    fn rank_favors_name_and_finds_words_in_different_path_segments() {
        let tags = vec![bitmap("smoke/warthog/icon"), bitmap("warthog/smoke_trail"), bitmap("FX/Smoke")];
        let names = |tags: Vec<Tag>| tags.into_iter().map(|tag| tag.path).collect::<Vec<_>>();
        let none = |_: &str| false;
        assert_eq!(names(ranked(&tags, "smoke", none)), ["FX/Smoke", "warthog/smoke_trail", "smoke/warthog/icon"]);
        assert_eq!(names(ranked(&tags, "smoke warthog bitmap", none)), ["warthog/smoke_trail", "smoke/warthog/icon"]);
        // A space is the `_` of a name, and the thing itself leads its parts.
        let tag = |group: &str, path: &str| Tag { path: path.into(), group: group.into(), address: format!("tag:{group}:{path}") };
        let tags = vec![tag("effe", "effects\\battle_rifle"), tag("bitm", "a\\battle_rifle_grip"), tag("weap", "objects\\battle_rifle")];
        assert_eq!(names(ranked(&tags, "battle rifle", none)), ["objects\\battle_rifle", "effects\\battle_rifle", "a\\battle_rifle_grip"]);
    }

    #[test]
    fn rank_reads_type_words_pasted_names_and_the_open_level() {
        let tag = |group: &str, path: &str| Tag { path: path.into(), group: group.into(), address: format!("tag:{group}:{path}") };
        let tags = vec![tag("mode", "a\\warthog"), tag("vehi", "a\\warthog"), tag("vehi", "b\\warthog"), tag("vehi", "b\\warthog_gun")];
        let ids = |tags: Vec<Tag>| tags.into_iter().map(|t| t.address).collect::<Vec<_>>();
        // The type word is not part of the name: the name stays exact, the type leads.
        assert_eq!(ids(ranked(&tags, "warthog vehi", |_| false))[..2], ["tag:vehi:a\\warthog", "tag:vehi:b\\warthog"]);
        // A pasted `path.type` keeps that type only.
        assert_eq!(ids(ranked(&tags, "a/warthog.vehicle", |_| false)), ["tag:vehi:a\\warthog"]);
        // Equal otherwise, the open level's tag leads.
        assert_eq!(ids(ranked(&tags, "warthog vehi", |a| a.ends_with("b\\warthog")))[0], "tag:vehi:b\\warthog");
    }

    #[test]
    fn halo_2_narrows_nothing_and_a_pasted_address_is_a_group_and_path() {
        assert_eq!(tokens("Halo 2 warthog").text, "warthog");
        assert_eq!(tokens("h2 warthog").text, "warthog");
        assert_eq!(tokens("halo 1 warthog").text, "halo 1 warthog");
        let pasted = tokens("tag:vehi:objects\\warthog");
        assert_eq!((pasted.group.as_deref(), pasted.text.as_str()), (Some("vehi"), "objects\\warthog"));
    }

    #[test]
    fn copy_names_the_tag_without_binding_it_to_the_source_level() {
        use crate::app::interact::{ClipAction, Source};
        let Some(Action::Clipboard(ClipAction::Copy(Source::Tag(path)))) = copy_path("tag:bitm:a\\b@ascension") else {
            panic!("expected a tag path")
        };
        assert_eq!(path, "tag:bitm:a\\b");
        assert!(copy_path("map:ascension").is_none());
    }

    #[test]
    fn a_tag_list_opens_the_editor_except_on_the_scenario() {
        let lens = |a: &str| editor_lens(&Address::parse(a).unwrap());
        assert_eq!(lens("tag:bitm:a\\b"), "primary");
        assert_eq!(lens("tag:scnr:a\\b"), "data");
    }
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(super) struct Restart {
    text: String,
    other_text: String,
    objects_active: bool,
    other_filters: (usize, usize, Vec<String>),
    class: String,
    origin: String,
    level_words: String,
    folds: tag_tree::Restart,
    selected: Option<String>,
    #[cfg(feature = "native")]
    bible: bool,
}

impl LibraryUi {
    pub(super) fn restart(&self) -> Restart {
        Restart {
            text: self.text.clone(),
            other_text: self.other_text.clone(),
            objects_active: self.objects_active,
            other_filters: self.other_filters.clone(),
            class: TYPES[self.ty].0.to_owned(),
            origin: ORIGINS[self.origin].0.to_owned(),
            level_words: self.level_words.clone(),
            folds: self.folds.restart(),
            selected: self.selected.clone(),
            #[cfg(feature = "native")]
            bible: self.bible,
        }
    }

    pub(super) fn restore_restart(&mut self, record: Restart, _app: &App) {
        self.text = record.text;
        self.other_text = record.other_text;
        self.objects_active = record.objects_active;
        self.other_filters = record.other_filters;
        if self.other_filters.0 >= TYPES.len() { self.other_filters.0 = 0; }
        if self.other_filters.1 >= ORIGINS.len() { self.other_filters.1 = 0; }
        self.ty = TYPES.iter().position(|(id, _)| *id == record.class).unwrap_or_default();
        self.origin = ORIGINS.iter().position(|(id, _)| *id == record.origin).unwrap_or_default();
        self.level_words = record.level_words;
        self.folds = tag_tree::Folds::from_restart(record.folds);
        self.selected = record.selected.filter(|s| matches!(Address::parse(s), Ok(Address::Tag { .. })));
        #[cfg(feature = "native")]
        {
            self.bible = record.bible;
            self.front_seen = _app.side_front();
        }
        self.reveal = None;
    }
}
