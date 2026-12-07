//! The tag tree (docs/apps/studio/frame.md, "Content"): every tag of the
//! repository by path, the folders of its path as a file tree with the count
//! of the tags under each, the tag's type a dim suffix. Only the rows of the
//! open folders are drawn, through a list clipper. Searching ranks matches
//! by name, type and path. A result can be revealed in the unfiltered tree.
//! The Repository (no level open) draws it as the left of three columns: a
//! click on a tag selects it, and the middle and right columns show its
//! fields. In the drawer a click selects, and Enter or a
//! double-click opens the tag from Here. The tree follows the chain: the tag
//! in front is the one selected, its folders open.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{Key, ListClipper, MouseButton, StyleVar, Ui};
use serde_json::{Value, json};

use super::tag_tree::{self, Node, Tag, Tree};
use super::{map_list::MapListUi, tags::preview};
use crate::app::frame::NodeType;
use crate::app::graph::Address;
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::Gpu;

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
    Tree(Tree),
    Search(Vec<Tag>),
}

#[derive(Default)]
pub struct LibraryUi {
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
    /// The folders that are open, by path.
    open: HashSet<String>,
    selected: Option<String>,
    /// The tag in front of the chain last frame; a change selects it.
    front_seen: Option<String>,
    /// A tag to scroll to once.
    reveal: Option<String>,
    preview: preview::Visual,
    /// The Art bible list shows in place of the tags.
    bible: bool,
    bible_state: super::reference::BibleUi,
}

impl LibraryUi {
    /// The addresses of the tags last read.
    pub fn shown(&self) -> Vec<String> {
        match &self.read {
            Some((_, Ok(View::Tree(tree)))) => tree.addresses(),
            Some((_, Ok(View::Search(tags)))) => tags.iter().map(|t| t.address.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// The tag selected in the tree.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Whether the folder at `path` is open.
    pub fn is_open(&self, path: &str) -> bool {
        self.open.contains(path)
    }

    fn query(&self) -> Value {
        let mut q = json!({});
        if !self.text.trim().is_empty() {
            q["text"] = json!(self.text.trim());
        }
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
            self.open.extend(tag_tree::folders_of(&key.path));
        }
        self.front_seen = Some(address.clone());
        self.reveal = Some(address.clone());
        self.selected = Some(address);
    }
}

/// Exact names lead, then name prefixes, then words that appear in more
/// specific parts of the path. Kind names (e.g. "bitmap") are searchable.
fn ranked(tags: Vec<Tag>, query: &str) -> Vec<Tag> {
    let query = query.trim().to_ascii_lowercase().replace('/', "\\");
    let words: Vec<_> = query.split_whitespace().collect();
    let mut hits: Vec<_> = tags
        .into_iter()
        .filter_map(|tag| {
            let path = tag.path.to_ascii_lowercase().replace('/', "\\");
            let name = path.rsplit('\\').next().unwrap_or(&path);
            let ty = NodeType::of_group(&tag.group).name.to_ascii_lowercase();
            let kind = crate::app::kinds::group_word(group_code(&tag.group)).unwrap_or("").to_ascii_lowercase();
            let group = tag.group.to_ascii_lowercase();
            let mut weight = 0;
            for &word in &words {
                weight += if name.starts_with(word) {
                    4
                } else if name.contains(word) {
                    3
                } else if path.contains(word) {
                    2
                } else if ty.contains(word) || kind.contains(word) || group.contains(word) {
                    1
                } else {
                    return None;
                };
            }
            let priority = match (name == query, path == query, name.starts_with(query.as_str())) {
                (true, ..) => 3,
                (_, true, _) => 2,
                (_, _, true) => 1,
                _ => 0,
            };
            Some(((priority, weight), tag))
        })
        .collect();
    hits.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.path.cmp(&y.path)).then_with(|| x.group.cmp(&y.group)));
    hits.into_iter().map(|(_, tag)| tag).collect()
}

/// Draw the tree in the current window; `id` keeps the drawer's and the
/// Repository's apart. `repo` is the Repository's column: a click on a tag
/// shows the fields at once.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut LibraryUi,
    id: &str,
    repo: bool,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    _actions: &mut Vec<Action>,
) {
    st.follow(app);
    let map = if id == "map-tags" {
        let Some(map) = app.session.is_open().then(|| crate::app::places::here_map(app)).flatten() else {
            ui.text_disabled("Open a map to browse its tags.");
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
    let mut query = st.query();
    query["map"] = json!(map);
    if map.is_some() {
        query["world"] = json!(app.session.world_rev());
    }
    if st.read.as_ref().is_none_or(|(q, r)| *q != query || r.is_err()) {
        let tag_type = query["type"].as_str();
        let tags: Result<Vec<Tag>, String> = if map.is_some() {
            if let Some(error) = &app.tags.error {
                Err(error.clone())
            } else {
                Ok(app.tags.tags().iter().filter_map(|entry| {
                    let group = tags::defs::fourcc_text(entry.group);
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
                .map(|rows| rows.into_iter().map(|r| Tag { path: r.path, group: r.group, address: r.address }).collect())
        };
        let answer = tags.map(|tags| {
            match query["text"].as_str() {
                Some(text) => View::Search(ranked(tags, text)),
                None => View::Tree(Tree::build(&tags)),
            }
        });
        st.read = Some((query, answer));
    }

    // One row: the heading, the tag count, and New tag at the right.
    let (title, new_id) = match &map {
        Some(map) => (format!("Tags in {map}"), "new-map-tag"),
        None => ("Tag Repository".to_owned(), "new-repository-tag"),
    };
    ui.align_text_to_frame_padding();
    theme::section(ui, &title);
    let right = ui.cursor_pos()[0] + ui.content_region_avail()[0];
    let picker_w = ui.calc_text_size(format!("New tag{}", super::controls::ELLIPSIS))[0]
        + 2.0 * ui.clone_style().frame_padding()[0];
    if let Some((_, Ok(View::Tree(tree)))) = &st.read {
        let count = format!("{} tags", grouped(tree.total));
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
        match &map {
            Some(map) => super::new_tag::open(app, crate::app::assets::NewTagScope::Map(map.clone())),
            None => super::new_tag::open(app, crate::app::assets::NewTagScope::Repository),
        }
    }
    // The art bible's cards, beside the tags, where cards or notes exist.
    if map.is_none() && super::reference::ready(app) {
        let mode = super::controls::segmented(ui, &["Tags", "Art bible"], &format!("library-mode-{id}"), usize::from(st.bible));
        if let Some(i) = mode {
            st.bible = i == 1;
        }
        if st.bible {
            super::reference::library(ui, app, &mut st.bible_state, &mut st.text, id, repo);
            return;
        }
    }
    // One row: the search takes what the combos leave, at least 160 pt.
    // Under that the combos take a row of their own, each half the width.
    let spacing = ui.clone_style().item_spacing()[0];
    let avail = ui.content_region_avail()[0];
    let combos = 132.0 + spacing + if map.is_none() { 116.0 + spacing } else { 0.0 };
    let wrapped = avail < 160.0 + combos;
    theme::search(
        ui,
        &format!("##library-text-{id}"),
        "Search tags",
        &mut st.text,
        if wrapped { avail } else { avail - combos },
    );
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
        }
    }
    let Some((_, answer)) = &st.read else {
        return;
    };
    let view = match answer {
        Ok(view) => view,
        Err(e) => {
            // An index that is still building says how far, wrapped to the pane.
            let building = e.contains("is building");
            let title = if building { "Building the tag index" } else { "Tags are unavailable" };
            let hint = if building {
                e.split_once(": ").map_or(e.as_str(), |(_, rest)| rest.split(" (").next().unwrap_or(rest))
            } else {
                e.as_str()
            };
            // Nothing counted yet: the disc is still being read.
            let hint = if building && hint.starts_with("0 of 0") { "Reading the disc\u{2026}" } else { hint };
            theme::empty_state(ui, theme::icon::DRIVE, title, hint);
            return;
        }
    };
    if let View::Search(tags) = view {
        let selected = st.selected.as_ref().filter(|address| tags.iter().any(|tag| tag.address == **address));
        ui.align_text_to_frame_padding();
        ui.text_disabled(format!("{} results", tags.len()));
        if let Some(address) = selected {
            let width = ui.calc_text_size("Reveal in tree")[0] + 16.0;
            let right = ui.cursor_pos()[0] + ui.content_region_avail()[0];
            ui.same_line_with_pos((right - width).max(0.0));
            if crate::ui::controls::ghost(ui, "Reveal in tree", "reveal-in-tree")
                && let Ok(address) = Address::parse(address)
            {
                st.text.clear();
                st.select(&address);
                return;
            }
        }
        let mut picked = None;
        let mut open_tag = None;
        let footer = ui.frame_height_with_spacing();
        // The tag list is data: the compact density.
        let dense = theme::density(ui, theme::Density::Compact);
        theme::panel_list_above(ui, &format!("##library-results-{id}"), footer, theme::row_h() + 16.0, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([ui.clone_style().item_spacing()[0], 0.0]));
            for i in ListClipper::new(tags.len()).begin(ui).iter() {
                let tag = &tags[i];
                let group = group_code(&tag.group);
                let kind = crate::app::kinds::group_word(group).unwrap_or(&tag.group);
                let (label_ink, changed) = edit_mark(app, st.level_tags.get(&tag.address).copied(), package_mark(&tag.address));
                let _ink = theme::tree_label_ink(label_ink);
                let (folder, name) = match tag.path.rsplit_once(['\\', '/']) {
                    Some((folder, name)) => (folder, name),
                    None => ("", tag.path.as_str()),
                };
                let _id = ui.push_id(tag.address.as_str());
                // The name row, then the folder path as a faint caption: 16 pt.
                let mut hit = theme::tree_row(
                    ui,
                    &format!("###library-result-{}", tag.address),
                    theme::TreeRow {
                        depth: 0,
                        open: None,
                        selected: selected == Some(&tag.address),
                        icon: Some(theme::type_glyph::tag(group)),
                        label: name,
                        note: Some(kind),
                        trailing: changed,
                    },
                );
                row_peek(ui, app, &mut st.preview, &tag.address, gpu, pictures);
                let [x, y] = ui.cursor_screen_pos();
                let width = ui.content_region_avail()[0].max(1.0);
                hit |= ui.invisible_button(format!("##library-result-path-{}", tag.address), [width, 16.0]);
                let caption = theme::fit(ui, folder, (width - 36.0).max(0.0));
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
        if ui.is_window_focused() && !ui.io().want_text_input() && ui.is_key_pressed(Key::Enter) {
            open_tag = open_tag.or_else(|| selected.cloned()).or_else(|| tags.first().map(|t| t.address.clone()));
        }
        if let Some(address) = open_tag {
            st.selected = Some(address.clone());
            open_fields(app, &address, map.as_deref());
        } else if let Some(address) = picked {
            st.selected = Some(address.clone());
            if repo {
                open_fields(app, &address, map.as_deref());
            }
        }
        return;
    }
    let View::Tree(tree) = view else { return };
    let rows = tree.rows(&st.open);
    let footer = ui.frame_height_with_spacing();
    let mut open_tag = None;
    let mut toggle = None;
    let mut picked = None;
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
        let hint = TYPES[st.ty].0;
        for i in ListClipper::new(rows.len()).begin(ui).iter() {
            let row = rows[i];
            match &tree.nodes[row.node] {
                Node::Folder { name, path, count, .. } => {
                    let count = grouped(*count);
                    let hit = theme::tree_row(
                        ui,
                        &format!("##lib-{id}-dir-{path}"),
                        theme::TreeRow {
                            depth: row.depth,
                            open: Some(st.open.contains(path)),
                            selected: false,
                            icon: None,
                            label: name,
                            note: None,
                            trailing: Some(&count),
                        },
                    );
                    if hit {
                        toggle = Some(path.clone());
                    }
                }
                Node::Tag { name, group, address } => {
                    let selected = st.selected.as_deref() == Some(address.as_str());
                    let ty = NodeType::of_group(group);
                    let code = group_code(group);
                    let kind = crate::app::kinds::group_word(code).unwrap_or(group);
                    let (label_ink, changed) = edit_mark(app, st.level_tags.get(address).copied(), package_mark(address));
                    let _ink = theme::tree_label_ink(label_ink);
                    // A broad filter such as Tag data still needs the specific type word.
                    let note = (hint.is_empty() || hint != ty.mark.to_string() || kind != ty.name).then_some(kind);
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
                    row_peek(ui, app, &mut st.preview, address, gpu, pictures);
                }
            }
        }
    });
    drop(dense);
    if let Some(path) = toggle
        && !st.open.remove(&path)
    {
        st.open.insert(path);
    }
    if let Some(address) = picked {
        st.selected = Some(address.clone());
        // On the Repository a click shows the tag in the columns at once.
        if repo && open_tag.is_none() {
            open_fields(app, &address, map.as_deref());
        }
    }
    if repo {
        ui.text_disabled("Click a tag to read it");
    } else {
        for (i, (key, what)) in [("Enter", "open"), ("Space", "peek"), ("P", "place"), ("B", "bring")].into_iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, 12.0);
            }
            theme::key_hint(ui, key, what);
        }
        if ui.is_item_hovered() {
            ui.set_item_tooltip("P and B come with take");
        }
    }
    if ui.is_window_focused() && !ui.io().want_text_input() && ui.is_key_pressed(Key::Enter) {
        open_tag = open_tag.or_else(|| st.selected.clone());
    }
    if let Some(address) = open_tag {
        open_fields(app, &address, map.as_deref());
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
pub(super) fn group_code(group: &str) -> map::FourCC {
    tags::defs::parse_fourcc(group).unwrap_or_else(|| {
        let mut code = [b' '; 4];
        if group.len() < 4 && group.is_ascii() {
            code[..group.len()].copy_from_slice(group.as_bytes());
            map::FourCC(code)
        } else {
            map::FourCC(*b"????")
        }
    })
}

/// `n` with a comma between thousands (`25,009`).
pub(super) fn grouped(n: usize) -> String {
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

fn row_peek(ui: &Ui, app: &mut App, visual: &mut preview::Visual, raw: &str, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    if !ui.is_item_hovered() {
        return;
    }
    let Ok(a) = Address::parse(raw) else { return };
    app.frame.hovered = Some(a.clone());
    if !ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::DELAY_NORMAL) {
        return;
    }
    if let Address::Tag { key, .. } = a
        && let Some(_tip) = ui.begin_tooltip()
    {
        ui.text(&key.path);
        visual.draw(ui, app, &key, gpu, pictures, "library-hover", 160.0);
    }
}

pub(super) fn open_fields(app: &mut App, address: &str, map: Option<&str>) {
    let Ok(address) = Address::parse(address) else { return };
    use crate::app::frame::Scope;
    let scope = map.map_or(Scope::Everywhere, |map| Scope::Level(map.to_owned()));
    app.frame.chain.open(crate::app::frame::Link {
        address,
        lens: "fields".into(),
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
    fn counts_group_thousands() {
        assert_eq!([grouped(7), grouped(999), grouped(1000), grouped(25009)], ["7", "999", "1,000", "25,009"]);
    }

    #[test]
    fn rank_favors_name_and_finds_words_in_different_path_segments() {
        let tags = vec![bitmap("smoke/warthog/icon"), bitmap("warthog/smoke_trail"), bitmap("FX/Smoke")];
        let names = |tags: Vec<Tag>| tags.into_iter().map(|tag| tag.path).collect::<Vec<_>>();
        assert_eq!(names(ranked(tags.clone(), "smoke")), ["FX/Smoke", "warthog/smoke_trail", "smoke/warthog/icon"]);
        assert_eq!(names(ranked(tags, "smoke warthog bitmap")), ["warthog/smoke_trail", "smoke/warthog/icon"]);
    }
}
