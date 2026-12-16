//! The tag tree (docs/apps/studio/frame.md, "Content"): every tag of the
//! repository by path, the folders of its path as a file tree with the count
//! of the tags under each, the tag's type a dim suffix. Only the rows of the
//! open folders are drawn, through a list clipper. Words typed list the
//! matches flat and ranked (Results: List, the default), count them against
//! the tags searched and move a cursor with Up and Down; a result can be
//! revealed in the unfiltered tree, and once the words hold still the top
//! match opens unless the tag in front is a match. As a tree (Results:
//! Folders) the words keep the tree to the tags they match by name, type and
//! path: every folder on a match's path open, the folders with none gone. A
//! folder can still be shut, and clearing the words gives back the folders
//! that were open (`tag_tree::Folds`).
//! Enter or a double-click opens the tag's editor, Alt its fields; rows offer
//! the shared hover card (`tags::preview::offer`).
//! The Repository (no level open) draws it as the left of three columns: a
//! click on a tag selects it, and the middle and right columns show its
//! fields. In the drawer a click selects, and Enter or a
//! double-click opens the tag from Here. The tree follows the chain: the tag
//! in front is the one selected, its folders open.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dear_imgui_rs::{Key, ListClipper, MouseButton, StyleVar, Ui};
use serde_json::{Value, json};

use super::tag_tree::{self, Node, Tag, Tree};
use super::{map_list::MapListUi, tags::preview};
use crate::app::frame::{NodeType, TagsHome};
use crate::app::graph::Address;
use crate::app::kinds;
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::Gpu;

pub(super) mod converted;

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


enum View {
    /// The tree, and while words filter it in folder order, how many tags
    /// they were matched against: it holds the matches only.
    Tree(Tree, Option<usize>),
    Search {
        tags: Vec<Tag>,
        /// How many tags the words were matched against.
        total: usize,
    },
}

#[derive(Default)]
pub struct LibraryUi {
    converted: converted::Results,
    text: String,
    ty: usize,
    origin: usize,
    /// The query the tree was read for, and the answer.
    read: Option<(Value, Result<View, String>)>,
    /// Addresses of tags in the open level, refreshed when its document changes.
    /// Only visible rows ask the live document about changed bytes.
    level_tags: HashMap<String, map::TagId>,
    level_rev: Option<u64>,
    /// The repository marks track the same immutable snapshot as package history.
    package_marks: Option<(Arc<::workspace::GameSet>, BTreeMap<String, &'static str>)>,
    /// The folders that are open, by path, and while words filter the
    /// tree in folder order, the ones shut.
    folds: tag_tree::Folds,
    selected: Option<String>,
    /// The tag in front of the chain last frame; a change selects it.
    front_seen: Option<String>,
    /// A tag to scroll to once.
    reveal: Option<String>,
    /// The result cursor was last moved by the keyboard, so its row has the
    /// hover card; a pointer movement takes it back.
    keyboard: bool,
    /// The Art bible list shows in place of the tags.
    bible: bool,
    /// The repository's sidebar drew the Art bible list last frame (the
    /// mode can be on while the list is not offered).
    bible_shown: bool,
    bible_state: super::reference::BibleUi,
    /// The search words and when (`Ui::time`) they last changed: a search
    /// that holds still opens its top match ([`SETTLE`]).
    settle: Option<(String, f64)>,
    /// The words whose top match was opened, so it opens once.
    followed: Option<String>,
}

/// How long (s) search words hold still before the top match opens, when
/// the tag in front is not one of the matches.
const SETTLE: f64 = 0.4;

impl LibraryUi {
    /// The addresses of the tags last read.
    pub fn shown(&self) -> Vec<String> {
        if converted::game(&self.text).is_some() {
            return self.converted.shown();
        }
        match &self.read {
            Some((_, Ok(View::Tree(tree, _)))) => tree.addresses(),
            Some((_, Ok(View::Search { tags, .. }))) => tags.iter().map(|t| t.address.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// The tags under the folder at `path` as the tree last read them (its
    /// filters applied): `(name, group, address)`.
    pub fn tags_under(&self, path: &str) -> Vec<(String, String, String)> {
        match &self.read {
            Some((_, Ok(View::Tree(tree, _)))) => {
                tree.under(path).into_iter().map(|(n, g, a)| (n.to_owned(), g.to_owned(), a.to_owned())).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Whether the sidebar shows the art bible's list in place of the
    /// tags, so the empty bench asks for a card, not a tag.
    pub(super) fn showing_bible(&self) -> bool {
        self.bible_shown
    }

    /// Why the art bible list beside shows no row, if it shows none.
    pub(super) fn bible_empty(&self) -> Option<&'static str> {
        self.bible_state.empty
    }

    /// The tag library as the list finds it: listed, missing, building or
    /// failed (`app::tags_side::Library`).
    pub(super) fn library(&self) -> crate::app::tags_side::Library<'_> {
        crate::app::tags_side::Library::of(match &self.read {
            Some((_, Err(e))) => Some(e.as_str()),
            _ => None,
        })
    }

    /// Select a tag (a click on its gallery card).
    pub(super) fn set_selected(&mut self, address: &str) {
        self.selected = Some(address.to_owned());
    }

    /// The tag selected in the tree.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Whether the folder at `path` is open as the tree draws it.
    pub fn is_open(&self, path: &str) -> bool {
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
                Some(word) => format!("{word}  {label}"),
                None => label,
            }
            .replace(['\\', '/'], " ");
            let name = t.path.rsplit(['\\', '/']).next().unwrap_or(&t.path);
            Tag { path: format!("{folder}\\{name}"), group: t.group.clone(), address: t.address.clone() }
        })
        .collect()
}

/// Exact names lead, then exact paths and name prefixes; among equals a tag
/// of the named type, then words in more specific parts of the path, then a
/// tag the open level holds (`here`). Type words (`bitmap`, `vehi`) are not
/// part of the name, and a pasted `path.vehicle` names its type.
fn ranked(tags: Vec<Tag>, query: &str, here: impl Fn(&str) -> bool) -> Vec<Tag> {
    let query = query.trim().to_ascii_lowercase().replace('/', "\\");
    let mut words: Vec<&str> = query.split_whitespace().collect();
    // Only an extension some searched tag has: a dot may be part of a name.
    let extension_of = |tag: &Tag| crate::app::kinds::extension_known(group_code(&tag.group)).unwrap_or("");
    let mut typed = Vec::new();
    for word in &mut words {
        if let Some((path, ext)) = word.rsplit_once('.')
            && !ext.is_empty()
            && tags.iter().any(|tag| extension_of(tag) == ext)
        {
            typed.push(ext);
            *word = path;
        }
    }
    let mut hits: Vec<_> = tags
        .into_iter()
        .filter_map(|tag| {
            let path = tag.path.to_ascii_lowercase().replace('/', "\\");
            let name = path.rsplit('\\').next().unwrap_or(&path);
            let code = group_code(&tag.group);
            let ty = NodeType::of_group(&tag.group).name.to_ascii_lowercase();
            let kind = crate::app::kinds::group_word(code).unwrap_or("").to_ascii_lowercase();
            let extension = extension_of(&tag);
            let group = tag.group.to_ascii_lowercase();
            if typed.iter().any(|t| *t != extension) {
                return None;
            }
            let (mut weight, mut of_type) = (0, false);
            let mut naming = Vec::new();
            for &word in &words {
                let is_type = word == group.trim() || word == kind || word == ty || word == extension;
                of_type |= is_type;
                if !is_type {
                    naming.push(word);
                }
                weight += if name.starts_with(word) {
                    4
                } else if name.contains(word) {
                    3
                } else if path.contains(word) {
                    2
                } else if is_type || ty.contains(word) || kind.contains(word) || group.contains(word) {
                    1
                } else {
                    return None;
                };
            }
            let naming = if naming.is_empty() { words.join(" ") } else { naming.join(" ") };
            let priority = match (name == naming, path == naming, name.starts_with(naming.as_str())) {
                (true, ..) => 3,
                (_, true, _) => 2,
                (_, _, true) => 1,
                _ => 0,
            };
            let in_level = here(&tag.address);
            Some(((priority, of_type, weight, in_level), tag))
        })
        .collect();
    hits.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.path.cmp(&y.path)).then_with(|| x.group.cmp(&y.group)));
    hits.into_iter().map(|(_, tag)| tag).collect()
}

/// The result cursor after Up (`-1`) or Down (`1`), held at the ends; with
/// none yet, the first row.
fn stepped(at: Option<usize>, delta: isize, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(at.map_or(0, |at| at.saturating_add_signed(delta).min(last)))
}

/// Draw the Tags home's tree in the current window. `repo` is the
/// Repository's column: a click on a tag shows the fields at once.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut LibraryUi,
    id: &str,
    repo: bool,
    _gpu: &mut Gpu<'_>,
    _pictures: &mut MapListUi,
    actions: &mut Vec<Action>,
) {
    st.follow(app);
    if id != "map-tags" && std::mem::take(&mut app.frame.tags_show_all) {
        st.text.clear();
        st.ty = 0;
        st.origin = 0;
        st.bible = false;
        app.frame.tags_home.maps.clear();
    }
    let map = if id == "map-tags" {
        let Some(map) = app.session.is_open().then(|| crate::app::places::here_map(app)).flatten() else {
            ui.text_disabled("Open a scenario to browse its tags.");
            return;
        };
        app.sync_tags();
        Some(map)
    } else {
        None
    };
    if st.level_rev != Some(app.session.world_rev()) {
        app.sync_tags();
        st.level_tags = app.tags.tags().iter().map(|t| {
            (format!("tag:{}:{}", tags::defs::fourcc_text(t.group), t.name), t.id)
        }).collect();
        st.level_rev = Some(app.session.world_rev());
    }
    if map.is_none() {
        let set = app.package_set();
        if st.package_marks.as_ref().is_none_or(|(old, _)| !Arc::ptr_eq(old, &set)) {
            let marks = crate::app::assets::package_tag_marks(&set);
            st.package_marks = Some((set, marks));
        }
    }
    let marks = st.package_marks.as_ref().filter(|_| map.is_none()).map(|(_, marks)| marks);
    let package_mark = |address: &str| marks.and_then(|m| m.get(address).copied());
    let home = if map.is_none() { app.frame.tags_home.clone() } else { TagsHome::default() };
    let tk = tokens(&st.text);
    // Words list the ranked matches flat; as a tree (Results: Folders) they
    // filter the tree in folder order.
    st.folds.set_filter(if home.by_type || !home.search_tree { "" } else { tk.text.as_str() });
    let by_maps = !home.maps.is_empty() || !tk.maps.is_empty();
    let index = app.index_now();
    let mut query = st.query(&home);
    if by_maps {
        query["index"] = json!(index.is_some());
    }
    query["map"] = json!(map);
    if map.is_some() {
        query["world"] = json!(app.session.world_rev());
    }
    if converted::game(&st.text).is_some() {
        st.read = None;
    } else if st.read.as_ref().is_none_or(|(q, r)| *q != query || r.is_err()) {
        let tag_type = query["type"].as_str();
        let tags: Result<Vec<Tag>, String> = if map.is_some() {
            if let Some(error) = &app.tags.error {
                Err(error.clone())
            } else {
                Ok(app.tags.tags().iter().filter_map(|entry| {
                    let group = kinds::normalise_group(&tags::defs::fourcc_text(entry.group));
                    let mark = NodeType::of_group(&group).mark;
                    if tag_type.is_some_and(|ty| !ty.starts_with(mark)) {
                        return None;
                    }
                    let key = tags::repo::TagKey::new(entry.group, &entry.name);
                    Some(Tag { path: entry.name.clone(), group, address: Address::tag(&key).to_string() })
                }).collect())
            }
        } else {
            crate::api::bench::library_tags(app, None, tag_type, query["origin"].as_str())
                .map(|rows| rows.into_iter().map(|r| Tag { path: r.path, group: kinds::normalise_group(&r.group), address: r.address }).collect())
        };
        let tags = tags.map(|tags| {
            tags.into_iter()
                .filter(|t| {
                    if tk.group.as_deref().is_some_and(|g| !has_group(&t.group, g)) {
                        return false;
                    }
                    if !by_maps {
                        return true;
                    }
                    let held = Address::parse(&t.address)
                        .ok()
                        .and_then(|a| index.as_ref()?.reach(&a))
                        .unwrap_or_default();
                    tk.maps.iter().all(|m| held.iter().any(|h| h.eq_ignore_ascii_case(m)))
                        && (home.maps.is_empty() || map_filter(&held, &home.maps, home.shared))
                })
                .collect::<Vec<_>>()
        });
        let answer = tags.map(|tags| {
            match query["text"].as_str() {
                // As a tree the words keep the matches in folder order.
                Some(text) if home.search_tree && !home.by_type => {
                    let total = tags.len();
                    View::Tree(Tree::build(&ranked(tags, text, |_| false)), Some(total))
                }
                Some(text) => {
                    let total = tags.len();
                    View::Search { tags: ranked(tags, text, |a| st.level_tags.contains_key(a)), total }
                }
                None if home.by_type => View::Tree(Tree::build(&by_type(&tags)), None),
                None => View::Tree(Tree::build(&tags), None),
            }
        });
        st.read = Some((query, answer));
    }

    // One row: the heading, the tag count, and New tag at the right.
    let (title, new_id) = match &map {
        Some(map) => (format!("Tags in {map}"), "new-map-tag"),
        None => ("Tags".to_owned(), "new-repository-tag"),
    };
    ui.align_text_to_frame_padding();
    theme::section(ui, &title);
    let right = ui.cursor_pos()[0] + ui.content_region_avail()[0];
    let picker_w = ui.calc_text_size(format!("New tag{}", super::controls::ELLIPSIS))[0]
        + 2.0 * ui.clone_style().frame_padding()[0];
    if let Some((_, Ok(View::Tree(tree, searched)))) = &st.read {
        let count = match searched {
            Some(of) => format!("{} of {} tags", grouped(tree.total), grouped(*of)),
            None => format!("{} tags", grouped(tree.total)),
        };
        let w = ui.calc_text_size(&count)[0];
        let x = right - picker_w - ui.clone_style().item_spacing()[0] - w;
        if x > ui.item_rect_max()[0] - ui.window_pos()[0] + 8.0 {
            ui.same_line_with_pos(x);
            ui.align_text_to_frame_padding();
            ui.text_disabled(&count);
        }
    }
    // The ghost's text, not its padding, ends at the content edge.
    ui.same_line_with_pos((right - picker_w + ui.clone_style().frame_padding()[0]).max(0.0));
    if super::controls::picker_text(ui, "New tag", new_id) {
        use crate::app::assets::NewTagScope;
        let scope = map.clone().map_or(NewTagScope::Repository, NewTagScope::Map);
        super::new_tag::open_with(app, scope, new_tag_context(st.selected.as_deref(), tk.group.as_deref()));
    }
    // The art bible's cards, beside the tags, where cards or notes exist.
    let bible_offered = map.is_none() && super::reference::ready(app);
    if bible_offered {
        let mode = super::controls::segmented(ui, &["Tag list", "Art bible"], &format!("library-mode-{id}"), usize::from(st.bible));
        if let Some(i) = mode {
            st.bible = i == 1;
        }
    }
    if map.is_none() {
        st.bible_shown = bible_offered && st.bible;
    }
    if bible_offered && st.bible {
        super::reference::library(ui, app, &mut st.bible_state, &mut st.text, id, repo);
        return;
    }
    // One row: the search takes what the combos leave, at least 160 pt.
    // Under that the combos take a row of their own, each half the width.
    let spacing = ui.clone_style().item_spacing()[0];
    let avail = ui.content_region_avail()[0];
    let combos = 132.0 + spacing + if map.is_none() { 116.0 + spacing } else { 0.0 };
    let wrapped = avail < 160.0 + combos || converted::game(&st.text).is_some();
    // The sidebar's search takes the keyboard when Cmd+L or Cmd+F asked.
    let focus = id == "here" && std::mem::take(&mut app.frame.library.focus);
    theme::search_focus(
        ui,
        &format!("##library-text-{id}"),
        "Search tags · h1 / h3",
        &mut st.text,
        if wrapped { avail } else { avail - combos },
        focus,
    );
    if let Some(game) = converted::game(&st.text) {
        st.converted.draw(ui, app, &st.text, game);
        return;
    }
    st.converted = Default::default();
    let (type_w, origin_w) = if wrapped {
        let half = ((avail - spacing) * 0.5).max(60.0);
        (if map.is_none() { half } else { avail }, half)
    } else {
        ui.same_line();
        (132.0, 116.0)
    };
    if let Some(_c) = theme::combo(ui, &format!("##library-type-{id}"), TYPES[st.ty].1, type_w) {
        for (i, (_, label)) in TYPES.iter().enumerate() {
            if ui.selectable_config(*label).selected(st.ty == i).build() {
                st.ty = i;
            }
        }
    }
    if map.is_none() {
        ui.same_line();
        if let Some(_c) = theme::combo(ui, &format!("##library-origin-{id}"), ORIGINS[st.origin].1, origin_w) {
            for (i, (_, label)) in ORIGINS.iter().enumerate() {
                if ui.selectable_config(*label).selected(st.origin == i).build() {
                    st.origin = i;
                }
            }
            for (label, prefix) in [("Halo 1 converted", "h1"), ("Halo 3 converted", "h3")] {
                if ui.selectable_config(label).build() {
                    st.text = format!("{prefix} {}", st.text);
                }
            }
        }
    }
    if map.is_none() {
        let names: Vec<String> = index.as_ref().map(|ix| ix.maps.keys().cloned().collect()).unwrap_or_default();
        let home = &mut app.frame.tags_home;
        ui.align_text_to_frame_padding();
        // A search lists its matches flat, or in the folder tree; with no
        // words the tree is by folder or by type.
        if tk.text.is_empty() {
            ui.text_disabled("View by");
            ui.same_line();
            if let Some(i) =
                super::controls::segmented(ui, &["Folders", "Type"], &format!("library-by-{id}"), usize::from(home.by_type))
            {
                home.by_type = i == 1;
            }
        } else {
            ui.text_disabled("Results");
            ui.same_line();
            let on = usize::from(home.search_tree && !home.by_type);
            if let Some(i) = super::controls::segmented(ui, &["List", "Folders"], &format!("library-results-as-{id}"), on) {
                home.search_tree = i == 1;
                home.by_type = false;
            }
        }
        // The picked maps as chips; a click drops one.
        let spacing = ui.clone_style().item_spacing()[0];
        let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
        let mut dropped = None;
        for (i, name) in home.maps.iter().enumerate() {
            let w = super::controls::filter_chip_width(ui, None, name);
            if i > 0 && ui.item_rect_max()[0] + spacing + w <= right {
                ui.same_line();
            }
            if super::controls::filter_chip(ui, None, name, &format!("library-map-{id}-{name}"), true) {
                dropped = Some(i);
            }
        }
        if let Some(i) = dropped {
            home.maps.remove(i);
        }
        let mut added = None;
        if names.iter().any(|n| !home.maps.contains(n))
            && let Some(_c) = theme::combo(ui, &format!("##library-addmap-{id}"), "Filter by map", 160.0)
        {
            for n in names.iter().filter(|n| !home.maps.contains(*n)) {
                if ui.selectable_config(n.as_str()).selected(false).build() {
                    added = Some(n.clone());
                }
            }
        }
        if let Some(n) = added {
            home.maps.push(n);
        }
        if !home.maps.is_empty() {
            ui.same_line();
            if let Some(i) = super::controls::segmented(
                ui,
                &["Only in", "Shared by"],
                &format!("library-mode-map-{id}"),
                usize::from(home.shared),
            ) {
                home.shared = i == 1;
            }
        }
    }
    let Some((_, answer)) = &st.read else {
        return;
    };
    let view = match answer {
        Ok(view) => view,
        Err(e) => {
            // With no tag open the centre draws the tab's one state
            // (`Studio::bench_body`, `app::tags_side::TagsEmpty`) and the
            // list stays quiet, so the two never disagree. With a tag open
            // the list says it here, from the top left as the tree is.
            let level = (id != "map-tags" && app.session.is_open())
                .then(|| app.loaded_map().map(|m| (m.to_owned(), app.shown_tags().tags().len())))
                .flatten();
            let state = crate::app::tags_side::TagsEmpty::of(
                level.as_ref().map(|(m, n)| (m.as_str(), *n)),
                crate::app::tags_side::Library::of(Some(e.as_str())),
            );
            if super::frame::bench_is_empty(app) && state.list_quiet() {
                return;
            }
            theme::section(ui, state.title());
            ui.text_wrapped(state.hint(false));
            for (k, (label, act)) in state.actions().into_iter().enumerate() {
                if k > 0 {
                    super::controls::same_line_if_fits(ui, label.split("###").next().unwrap_or(&label));
                }
                let (text, sid) = label.split_once("###").unwrap_or((label.as_str(), "tags-empty"));
                // The first is the primary action; the rest are links.
                let pressed = if k == 0 {
                    super::controls::action(ui, text, sid)
                } else {
                    super::controls::ghost(ui, text, sid)
                };
                if pressed {
                    match act {
                        crate::app::tags_side::EmptyAction::SetUpLibrary => {
                            app.frame.home_extract = true;
                            actions.push(Action::ShowHome);
                        }
                        crate::app::tags_side::EmptyAction::BrowseLevel => {
                            actions.push(Action::Row(crate::ui::content_rows::Row::MapTags));
                        }
                        crate::app::tags_side::EmptyAction::OpenLevel => {
                            actions.push(Action::ShowHome);
                        }
                    }
                }
            }
            return;
        }
    };
    if let View::Search { tags, total } = view {
        let mut cursor = st.selected.as_ref().and_then(|address| tags.iter().position(|tag| tag.address == *address));
        let mut moved = false;
        if ui.is_window_focused() {
            let delta = if ui.is_key_pressed(Key::DownArrow) {
                1
            } else if ui.is_key_pressed(Key::UpArrow) {
                -1
            } else {
                0
            };
            if delta != 0 {
                cursor = stepped(cursor, delta, tags.len());
                st.selected = cursor.map(|i| tags[i].address.clone());
                st.keyboard = true;
                moved = true;
            }
        }
        if ui.io().mouse_delta() != [0.0, 0.0] {
            st.keyboard = false;
        }
        let selected = cursor.map(|i| &tags[i].address);
        ui.align_text_to_frame_padding();
        let scope = map.as_ref().map_or_else(|| "tags".to_owned(), |map| format!("in {map}"));
        ui.text_disabled(format!("{} of {} {scope}", grouped(tags.len()), grouped(*total)));
        if let Some(address) = selected {
            let width = ui.calc_text_size("Reveal in tree")[0] + 16.0;
            let right = ui.cursor_pos()[0] + ui.content_region_avail()[0];
            ui.same_line_with_pos((right - width).max(0.0));
            if crate::ui::controls::ghost(ui, "Reveal in tree", "reveal-in-tree")
                && let Ok(address) = Address::parse(address)
            {
                // The tree by folder, where its folders are.
                st.text.clear();
                st.select(&address);
                app.frame.tags_home.by_type = false;
                return;
            }
        }
        let mut picked = None;
        // The tag in front follows a search on the Repository: once the
        // words hold still, the top match opens, unless the tag in front is
        // one of the matches already.
        if repo && !tags.is_empty() {
            let now = ui.time();
            if st.settle.as_ref().is_none_or(|(words, _)| *words != tk.text) {
                st.settle = Some((tk.text.clone(), now));
            }
            if let Some((words, since)) = st.settle.clone()
                && st.followed.as_ref() != Some(&words)
            {
                if now - since >= SETTLE {
                    st.followed = Some(words);
                    let front = app.frame.chain.current().map(|l| l.address.to_string());
                    if !front.is_some_and(|f| tags.iter().any(|t| t.address == f)) {
                        picked = Some(tags[0].address.clone());
                    }
                } else {
                    crate::perf::keep_drawing("tag search settles");
                }
            }
        }
        let mut open_tag = None;
        let footer = ui.frame_height_with_spacing();
        // The tag list is data: the compact density.
        let dense = theme::density(ui, theme::Density::Compact);
        theme::panel_list_above(ui, &format!("##library-results-{id}"), footer, theme::row_h() + 16.0, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([ui.clone_style().item_spacing()[0], 0.0]));
            let mut clipper = ListClipper::new(tags.len()).begin(ui);
            if let (true, Some(at)) = (moved, cursor) {
                clipper.include_item_by_index(at);
            }
            for i in clipper.iter() {
                let tag = &tags[i];
                let group = group_code(&tag.group);
                let kind = kinds::group_label(group);
                let (label_ink, changed) = edit_mark(app, st.level_tags.get(&tag.address).copied(), package_mark(&tag.address));
                let _ink = theme::tree_label_ink(label_ink);
                let (folder, name) = match tag.path.rsplit_once(['\\', '/']) {
                    Some((folder, name)) => (folder, name),
                    None => ("", tag.path.as_str()),
                };
                let _id = ui.push_id(tag.address.as_str());
                let on = cursor == Some(i);
                // The name row, then the group and folder as a faint caption: 16 pt.
                let mut hit = theme::tree_row(
                    ui,
                    &format!("###library-result-{}", tag.address),
                    theme::TreeRow {
                        depth: 0,
                        open: None,
                        selected: on,
                        icon: Some(theme::type_glyph::tag(group)),
                        label: name,
                        note: Some(&kind),
                        trailing: changed,
                    },
                );
                // A tag drags to a reference field, the viewport or a palette.
                super::interact::drag_source(ui, name, || crate::app::interact::Payload::Tag(tag.address.clone()));
                row_peek(ui, app, &tag.address);
                if on && st.keyboard {
                    keyboard_peek(ui, &tag.address);
                }
                if on && moved {
                    ui.set_scroll_here_y(0.5);
                }
                let [x, y] = ui.cursor_screen_pos();
                let width = ui.content_region_avail()[0].max(1.0);
                hit |= ui.invisible_button(format!("##library-result-path-{}", tag.address), [width, 16.0]);
                row_peek(ui, app, &tag.address);
                let caption = theme::fit(ui, &format!("{}  {folder}", tag.group), (width - 36.0).max(0.0));
                ui.get_window_draw_list().add_text([x + 28.0, y], theme::FAINT, &caption);
                if hit {
                    picked = Some(tag.address.clone());
                    if ui.is_mouse_double_clicked(MouseButton::Left) {
                        open_tag = Some(tag.address.clone());
                    }
                }
            }
        });
        drop(dense);
        ui.text_disabled("Up/Down move \u{b7} Enter opens \u{b7} Alt+Enter opens Tag data");
        if ui.is_window_focused() && ui.is_key_pressed(Key::Enter) {
            open_tag = open_tag.or_else(|| selected.cloned()).or_else(|| tags.first().map(|t| t.address.clone()));
        }
        if open_tag.is_some() || picked.is_some() {
            app.frame.side.clear_folder();
        }
        let fields = ui.io().key_alt();
        let open = |app: &mut App, address: &str| {
            if fields {
                open_fields(app, address, map.as_deref());
            } else {
                open_editor(app, address, map.as_deref());
            }
        };
        if let Some(address) = open_tag {
            st.selected = Some(address.clone());
            open(app, &address);
        } else if let Some(address) = picked {
            st.selected = Some(address.clone());
            if repo || fields {
                open(app, &address);
            }
        }
        return;
    }
    let View::Tree(tree, _) = view else { return };
    let rows = st.folds.rows(tree);
    let by_type_tree = map.is_none() && home.by_type && tk.text.is_empty();
    let footer = ui.frame_height_with_spacing();
    let mut open_tag = None;
    let mut toggle = None;
    let mut picked = None;
    // The folder the Tags home's side shows the gallery of (a click on it).
    let front = app.side_front();
    let folder_on = if repo { app.frame.side.settle(front.as_deref()).map(str::to_owned) } else { None };
    let mut folder_picked = None;
    // The tag tree is data: the compact density.
    let dense = theme::density(ui, theme::Density::Compact);
    theme::panel_list_above(ui, &format!("##library-tree-{id}"), footer, theme::row_h(), || {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([ui.clone_style().item_spacing()[0], 0.0]));
        // Scroll to a tag the chain brought to the front.
        if let Some(address) = st.reveal.take()
            && let Some(at) = tree.position(&rows, &address)
        {
            ui.set_scroll_y((at as f32 * theme::row_h() - ui.window_size()[1] * 0.4).max(0.0));
        }
        if rows.is_empty() && st.folds.filtering() {
            ui.text_disabled("No tags match");
        }
        let hint = TYPES[st.ty].0;
        for i in ListClipper::new(rows.len()).begin(ui).iter() {
            let row = rows[i];
            match &tree.nodes[row.node] {
                Node::Folder { name, path, count, .. } => {
                    let count = grouped(*count);
                    // A View by Type folder reads `Biped  bipd` (the word,
                    // its code faint beside it, and the code on hover); an
                    // unnamed type is its lower-case code alone.
                    let (label, note, tip) = if by_type_tree && row.depth == 0 {
                        match name.split_once("  ") {
                            Some((word, code)) => (word, Some(code), code),
                            None => (name.as_str(), None, name.as_str()),
                        }
                    } else {
                        (name.as_str(), None, "")
                    };
                    let hit = theme::tree_row(
                        ui,
                        &format!("##lib-{id}-dir-{path}"),
                        theme::TreeRow {
                            depth: row.depth,
                            open: Some(st.folds.is_open(path)),
                            selected: folder_on.as_deref() == Some(path.as_str()),
                            icon: None,
                            label,
                            note,
                            trailing: Some(&count),
                        },
                    );
                    if !tip.is_empty() && ui.is_item_hovered() {
                        ui.set_item_tooltip(tip);
                    }
                    if hit {
                        toggle = Some(path.clone());
                        folder_picked = Some(path.clone());
                    }
                }
                Node::Tag { name, group, address } => {
                    let selected = st.selected.as_deref() == Some(address.as_str());
                    let ty = NodeType::of_group(group);
                    let code = group_code(group);
                    let kind = kinds::group_label(code);
                    let (label_ink, changed) = edit_mark(app, st.level_tags.get(address).copied(), package_mark(address));
                    let _ink = theme::tree_label_ink(label_ink);
                    // A broad filter such as Tag data still needs the specific
                    // type word; View by Type's folder already names the type.
                    let note = (!by_type_tree && (hint.is_empty() || hint != ty.mark.to_string() || kind != ty.name)).then_some(kind.as_str());
                    let hit = theme::tree_row(
                        ui,
                        &format!("##lib-{id}-{address}"),
                        theme::TreeRow {
                            depth: row.depth,
                            open: None,
                            selected,
                            icon: Some(theme::type_glyph::tag(code)),
                            label: name,
                            note,
                            trailing: changed,
                        },
                    );
                    if hit {
                        picked = Some(address.clone());
                        if ui.is_mouse_double_clicked(MouseButton::Left) {
                            open_tag = Some(address.clone());
                        }
                    }
                    super::interact::drag_source(ui, name, || crate::app::interact::Payload::Tag(address.clone()));
                    row_peek(ui, app, address);
                }
            }
        }
    });
    drop(dense);
    if let Some(path) = toggle {
        st.folds.toggle(&path);
    }
    if repo && let Some(path) = folder_picked {
        app.frame.side.pick_folder(&path, front.as_deref());
    }
    let fields = ui.io().key_alt();
    let open = |app: &mut App, address: &str| {
        if fields {
            open_fields(app, address, map.as_deref());
        } else {
            open_editor(app, address, map.as_deref());
        }
    };
    if let Some(address) = picked {
        st.selected = Some(address.clone());
        if repo {
            app.frame.side.clear_folder();
        }
        // On the Repository a click shows the tag in the columns at once.
        if (repo || fields) && open_tag.is_none() {
            open(app, &address);
        }
    }
    ui.text_disabled(if app.session.is_open() {
        "Click a tag to open it \u{b7} Alt-click for Tag data \u{b7} drag one onto the Scenario tab to use it"
    } else {
        "Click a tag to open it \u{b7} Alt-click for Tag data"
    });
    if ui.is_window_focused() && !ui.io().want_text_input() && ui.is_key_pressed(Key::Enter) {
        open_tag = open_tag.or_else(|| st.selected.clone());
    }
    if let Some(address) = open_tag {
        open(app, &address);
    }
}

/// Label tone and the independent, visible mark for an edited tag.
fn edit_mark(app: &App, id: Option<map::TagId>, package: Option<&'static str>) -> ([f32; 4], Option<&'static str>) {
    let entry = id.and_then(|id| app.tags.tag(id));
    let writable = entry.is_some_and(|t| t.access == crate::app::tag_doc::Access::Edit);
    let mark = if id.is_some_and(|id| app.tags.is_changed(id)) { Some("Edited") } else { package };
    (if writable || mark.is_some() { theme::TEXT } else { theme::DIM }, mark)
}

/// Catalogues encode groups containing spaces (including sky) as eight hex digits.
pub(crate) fn group_code(group: &str) -> map::FourCC {
    tags::defs::parse_fourcc(&kinds::normalise_group(group)).unwrap_or(map::FourCC(*b"????"))
}

/// `n` with a comma between thousands (`25,009`).
pub(crate) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The row just drawn is under the pointer: it is what Space peeks (a sound
/// auditions instead) and it offers the hover card.
fn row_peek(ui: &Ui, app: &mut App, raw: &str) {
    if !ui.is_item_hovered() {
        return;
    }
    let Ok(a) = Address::parse(raw) else { return };
    let Address::Tag { key, .. } = &a else { return };
    preview::offer(ui, key, "");
    if !matches!(preview::peek_kind(key.group), preview::PeekKind::Sound { .. }) {
        app.frame.hovered = Some(a);
    }
}

fn keyboard_peek(ui: &Ui, raw: &str) {
    if let Ok(Address::Tag { key, .. }) = Address::parse(raw) {
        preview::offer_keyboard(ui, &key, "");
    }
}

pub(super) fn open_fields(app: &mut App, address: &str, map: Option<&str>) {
    open_lens(app, address, map, "data");
}

/// The tag in its own editor (the bench's primary lens), which is the field
/// form where its group has no other. What a click in a tag list does.
pub(super) fn open_editor(app: &mut App, address: &str, map: Option<&str>) {
    let Ok(parsed) = Address::parse(address) else { return };
    open_lens(app, address, map, editor_lens(&parsed));
}

/// A scenario's primary lens is the level itself, which a tag list sits
/// beside already, so picking its tag shows its fields.
pub(super) fn editor_lens(address: &Address) -> &'static str {
    match address {
        Address::Tag { key, .. } if key.group.0 == *b"scnr" => "data",
        _ => "primary",
    }
}

fn open_lens(app: &mut App, address: &str, map: Option<&str>, lens: &str) {
    let Ok(address) = Address::parse(address) else { return };
    use crate::app::frame::Scope;
    let scope = map.map_or(Scope::Everywhere, |map| Scope::Level(map.to_owned()));
    app.frame.chain.open(crate::app::frame::Link {
        address,
        lens: lens.into(),
        selection: None,
        scope,
    });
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
        assert_eq!(edit_mark(&app, None, None), (theme::DIM, None));
        assert_eq!(edit_mark(&app, Some(id), None), (theme::TEXT, None));
        let edit = crate::app::tag_api::set_field(&app.tags, id, "speed", &json!(3.0)).unwrap();
        app.dispatch(Action::Tag(edit));
        assert_eq!(edit_mark(&app, Some(id), None), (theme::TEXT, Some("Edited")));
        app.tags.undo().unwrap();
        assert_eq!(edit_mark(&app, Some(id), None), (theme::TEXT, None));
        assert_eq!(edit_mark(&app, None, Some("Edited")), (theme::TEXT, Some("Edited")));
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
        let unknown = by_type(&[tag("ZZ  ", "thing")]);
        assert_eq!(unknown[0].path.split('\\').next(), Some("zz"));
    }

    #[test]
    fn search_takes_an_upper_case_code_the_word_and_guerilla_extension() {
        let tag = |group: &str, path: &str| Tag { path: path.into(), group: group.into(), address: format!("tag:{group}:{path}") };
        let tags = vec![tag("bipd", "characters\\elite"), tag("weap", "weapons\\rifle")];
        let none = |_: &str| false;
        for query in ["BIPD", "biped", ".biped"] {
            let hits = ranked(tags.clone(), query, none);
            assert_eq!(hits.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), ["characters\\elite"], "{query}");
        }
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
        assert_eq!(names(ranked(tags.clone(), "smoke", none)), ["FX/Smoke", "warthog/smoke_trail", "smoke/warthog/icon"]);
        assert_eq!(names(ranked(tags, "smoke warthog bitmap", none)), ["warthog/smoke_trail", "smoke/warthog/icon"]);
    }

    #[test]
    fn rank_reads_type_words_pasted_names_and_the_open_level() {
        let tag = |group: &str, path: &str| Tag { path: path.into(), group: group.into(), address: format!("tag:{group}:{path}") };
        let tags = vec![tag("mode", "a\\warthog"), tag("vehi", "a\\warthog"), tag("vehi", "b\\warthog"), tag("vehi", "b\\warthog_gun")];
        let ids = |tags: Vec<Tag>| tags.into_iter().map(|t| t.address).collect::<Vec<_>>();
        // The type word is not part of the name: the name stays exact, the type leads.
        assert_eq!(ids(ranked(tags.clone(), "warthog vehi", |_| false))[..2], ["tag:vehi:a\\warthog", "tag:vehi:b\\warthog"]);
        // A pasted `path.type` keeps that type only.
        assert_eq!(ids(ranked(tags.clone(), "a/warthog.vehicle", |_| false)), ["tag:vehi:a\\warthog"]);
        // Equal otherwise, the open level's tag leads.
        assert_eq!(ids(ranked(tags, "warthog vehi", |a| a.ends_with("b\\warthog")))[0], "tag:vehi:b\\warthog");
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
    fn the_result_cursor_holds_at_the_ends() {
        assert_eq!(stepped(None, -1, 3), Some(0));
        assert_eq!(stepped(Some(0), -1, 3), Some(0));
        assert_eq!(stepped(Some(2), 1, 3), Some(2));
        assert_eq!(stepped(Some(0), 1, 3), Some(1));
        assert_eq!(stepped(None, 1, 0), None);
    }

    #[test]
    fn a_tag_list_opens_the_editor_except_on_the_scenario() {
        let lens = |a: &str| editor_lens(&Address::parse(a).unwrap());
        assert_eq!(lens("tag:bitm:a\\b"), "primary");
        assert_eq!(lens("tag:scnr:a\\b"), "data");
    }
}
