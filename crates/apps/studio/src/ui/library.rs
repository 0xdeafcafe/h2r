//! The tag tree (docs/apps/studio/frame.md, "Content"): every tag of the
//! repository by path, the folders of its path as a file tree with the count
//! of the tags under each, the tag's type a dim suffix. Only the rows of the
//! open folders are drawn, through a list clipper. The search narrows the
//! tree and opens the folders of its hits; the Type and Origin filters stay.
//! The Repository (no level open) draws it as the left of three columns: a
//! click on a tag selects it, and the middle and right columns show its
//! fields and its links. In the drawer a click selects, and Enter or a
//! double-click opens the tag from Here. The tree follows the chain: the tag
//! in front is the one selected, its folders open.
use std::collections::HashSet;

use dear_imgui_rs::{Key, ListClipper, MouseButton, Ui};
use serde_json::{Value, json};

use super::tag_tree::{self, Node, Tag, Tree};
use crate::app::frame::NodeType;
use crate::app::graph::Address;
use crate::app::{Action, App};
use crate::theme;

const TYPES: [(&str, &str); 9] = [
    ("", "any"),
    ("T", "[T] Tag data"),
    ("M", "[M] Model"),
    ("H", "[H] Material"),
    ("B", "[B] Bitmap"),
    ("S", "[S] Sound"),
    ("A", "[A] Animation"),
    ("F", "[F] Effect"),
    ("U", "[U] Screen, HUD"),
];
const ORIGINS: [(&str, &str); 3] = [("", "any"), ("disc", "disc"), ("map pack", "map pack")];

/// A search with more hits than this does not open every folder.
const AUTO_OPEN_MAX: usize = 1500;
/// Points a depth indents a row.
const INDENT: f32 = 14.0;

#[derive(Default)]
pub struct LibraryUi {
    text: String,
    ty: usize,
    origin: usize,
    /// The query the tree was read for, and the answer.
    read: Option<(Value, Result<Tree, String>)>,
    /// The folders that are open, by path.
    open: HashSet<String>,
    selected: Option<String>,
    /// The tag in front of the chain last frame; a change selects it.
    front_seen: Option<String>,
    /// A tag to scroll to once.
    reveal: Option<String>,
}

impl LibraryUi {
    /// The addresses of the tags last read.
    pub fn shown(&self) -> Vec<String> {
        match &self.read {
            Some((_, Ok(tree))) => tree.addresses(),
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

/// Draw the tree in the current window; `id` keeps the drawer's and the
/// Repository's apart. `repo` is the Repository's column: a click on a tag
/// shows it in the columns at once.
pub fn draw(ui: &Ui, app: &mut App, st: &mut LibraryUi, id: &str, repo: bool, _actions: &mut Vec<Action>) {
    st.follow(app);
    let query = st.query();
    if st.read.as_ref().is_none_or(|(q, r)| *q != query || r.is_err()) {
        let before = st.read.as_ref().map(|(q, _)| q["text"].clone());
        let answer = crate::api::bench::library_tags(
            app,
            query["text"].as_str(),
            query["type"].as_str(),
            query["origin"].as_str(),
        )
        .map(|rows| {
            let tags: Vec<Tag> =
                rows.into_iter().map(|r| Tag { path: r.path, group: r.group, address: r.address }).collect();
            Tree::build(&tags)
        });
        // A new search opens the folders of its hits; no search leaves the
        // folders of the selected tag.
        if before.as_ref() != Some(&query["text"]) && !(before.is_none() && query["text"].is_null()) {
            match &answer {
                Ok(tree) if query["text"].is_string() && tree.total <= AUTO_OPEN_MAX => st.open = tree.folders(),
                _ => st.open.clear(),
            }
            if let Some(Ok(a)) = st.selected.as_deref().map(Address::parse)
                && let Address::Tag { key, .. } = &a
            {
                st.open.extend(tag_tree::folders_of(&key.path));
            }
        }
        st.read = Some((query, answer));
    }

    theme::section(ui, "CONTENT  every tag of every map");
    ui.set_next_item_width((ui.content_region_avail()[0] - 8.0).max(120.0));
    ui.input_text(format!("##library-text-{id}"), &mut st.text)
        .hint(format!("{} Search the path", theme::icon::SEARCH))
        .build();
    ui.set_next_item_width(((ui.content_region_avail()[0] - 90.0) * 0.5).clamp(80.0, 150.0));
    if let Some(_c) = ui.begin_combo(format!("Type##library-type-{id}"), TYPES[st.ty].1) {
        for (i, (_, label)) in TYPES.iter().enumerate() {
            if ui.selectable_config(*label).selected(st.ty == i).build() {
                st.ty = i;
            }
        }
    }
    ui.same_line();
    ui.set_next_item_width(((ui.content_region_avail()[0] - 70.0).max(60.0)).min(110.0));
    if let Some(_c) = ui.begin_combo(format!("Origin##library-origin-{id}"), ORIGINS[st.origin].1) {
        for (i, (_, label)) in ORIGINS.iter().enumerate() {
            if ui.selectable_config(*label).selected(st.origin == i).build() {
                st.origin = i;
            }
        }
    }
    let Some((_, answer)) = &st.read else {
        return;
    };
    let tree = match answer {
        Ok(t) => t.clone(),
        Err(e) => {
            ui.text_disabled(format!("The tree reads the Index: {e}"));
            return;
        }
    };
    ui.text_disabled(format!("{} tags", tree.total));

    let rows = tree.rows(&st.open);
    let footer = ui.frame_height_with_spacing();
    let mut open_tag = None;
    let mut toggle = None;
    let mut picked = None;
    theme::panel_body_above(ui, &format!("##library-tree-{id}"), footer, || {
        // Scroll to a tag the chain brought to the front.
        if let Some(address) = st.reveal.take()
            && let Some(at) = tree.position(&rows, &address)
        {
            let row_h = ui.text_line_height_with_spacing();
            ui.set_scroll_y((at as f32 * row_h - ui.window_size()[1] * 0.4).max(0.0));
        }
        let hint = TYPES[st.ty].0;
        for i in ListClipper::new(rows.len()).begin(ui).iter() {
            let row = rows[i];
            let x = row.depth as f32 * INDENT;
            match &tree.nodes[row.node] {
                Node::Folder { name, path, count, .. } => {
                    let open = st.open.contains(path);
                    let label = format!("##lib-{id}-dir-{path}");
                    if ui.selectable_config(&label).build() {
                        toggle = Some(path.clone());
                    }
                    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
                    let list = ui.get_window_draw_list();
                    let y = min[1] + (max[1] - min[1] - ui.text_line_height()) * 0.5;
                    let arrow = if open { "v" } else { ">" };
                    list.add_text([min[0] + x + 4.0, y], theme::DIM, arrow);
                    list.add_text([min[0] + x + INDENT + 4.0, y], theme::TEXT, name);
                    let n = count.to_string();
                    list.add_text([max[0] - ui.calc_text_size(&n)[0] - 6.0, y], theme::DIM, &n);
                }
                Node::Tag { name, group, address } => {
                    let selected = st.selected.as_deref() == Some(address.as_str());
                    let label = format!("##lib-{id}-{address}");
                    if ui.selectable_config(&label).selected(selected).allow_double_click(true).build() {
                        picked = Some(address.clone());
                        if ui.is_mouse_double_clicked(MouseButton::Left) {
                            open_tag = Some(address.clone());
                        }
                    }
                    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
                    let list = ui.get_window_draw_list();
                    let y = min[1] + (max[1] - min[1] - ui.text_line_height()) * 0.5;
                    let t = NodeType::of_group(group);
                    let x0 = min[0] + x + INDENT + 4.0;
                    list.add_text([x0, y], t.colour(), name);
                    // The type, dim after the name: not when a Type is chosen,
                    // as every row is of it.
                    if hint.is_empty() || hint != t.mark.to_string() {
                        list.add_text([x0 + ui.calc_text_size(name)[0] + 6.0, y], theme::DIM, group);
                    }
                    if ui.is_item_hovered() {
                        if let Ok(a) = Address::parse(address) {
                            app.frame.hovered = Some(a);
                        }
                        ui.set_item_tooltip(address.strip_prefix("tag:").unwrap_or(address));
                    }
                    let _ = max;
                }
            }
        }
    });
    if let Some(path) = toggle
        && !st.open.remove(&path)
    {
        st.open.insert(path);
    }
    if let Some(address) = picked {
        st.selected = Some(address.clone());
        // On the Repository a click shows the tag in the columns at once.
        if repo && let Ok(a) = Address::parse(&address) {
            st.front_seen = Some(address);
            app.frame.chain.restore(None);
            // Its fields in the middle column; a type's preview is its lens.
            let lens = if NodeType::of(&a) == NodeType::TAG { "primary" } else { "fields" };
            super::frame::hop_lens(app, a, lens);
        }
    }
    ui.text_disabled(if repo {
        "Click a tag to read it"
    } else {
        "Enter opens   Space peeks   P place   B bring: P and B come with take"
    });
    if !repo && ui.is_window_focused() && !ui.io().want_text_input() && ui.is_key_pressed(Key::Enter) {
        open_tag = open_tag.or_else(|| st.selected.clone());
    }
    if let Some(a) = open_tag.and_then(|s| Address::parse(&s).ok()) {
        // A row opens from Here: the chain starts again at it.
        app.frame.chain.restore(None);
        super::frame::hop(app, a);
    }
}
