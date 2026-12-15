//! The Bytes lens (docs/apps/studio/bytes-lens.md): a tag's bytes as a
//! structured hex editor. The field tree on the left and the hex grid in
//! the middle share one selection with the Fields lens; every byte is
//! tinted by the kind of field it belongs to; the inspector on the right
//! reads the cursor as typed values and writes them back. Edits go
//! through the tag editor's own command (`app::byte_map::write`), so
//! Undo and Redo take them back. The model (the field map, readings,
//! find, go to, diff) is `app::byte_map`, which `tag.bytes` shares.
use std::collections::HashSet;
use std::ffi::CStr;

use dear_imgui_rs::{Key, ListClipper, MouseButton, Ui, sys};
use map::TagId;

use crate::app::byte_map::{self, ByteMap, FindMode, NodeKind, Reading, Tone};
use crate::app::field_addr::{FieldAddr, FieldPath};
use crate::app::{Action, App, TagAction, TagDoc, tag_api};
use crate::fields::{Element, PanelState, Selected};
use crate::theme::{self, Fonts, icon};
use crate::ui::controls;

/// Bytes on a grid row.
const ROW: u32 = 16;
/// Find stops after this many hits.
const HITS: usize = 10_000;
/// Changes the inspector lists at most.
const CHANGES_SHOWN: usize = 200;
/// A map with at most this many nodes is rebuilt on every edit (a write
/// to a block's pair moves its elements); a bigger one when the tag's
/// shape changes or this lens writes a pair.
const SMALL_MAP: usize = 4096;

/// A place a person marked, to come back to.
#[derive(Clone, Debug)]
struct Bookmark {
    tag: TagId,
    offset: u32,
    len: u32,
    label: String,
}

/// The lens's state, kept with the Tags tool's.
#[derive(Default)]
pub struct BytesView {
    map: ByteMap,
    /// What the map was built for: the tag, its shape and its edits.
    built: Option<(TagId, u64, u64)>,
    /// A write from this lens touched a pointer: build again.
    stale: bool,
    /// The selection, from the tag's start: `anchor` to `cursor`, both in.
    cursor: u32,
    anchor: u32,
    /// The next typed digit is the byte's high nibble.
    high: bool,
    /// Typed digits merge into one undo step until the cursor is moved.
    run: u64,
    dragging: bool,
    /// The node the tree has selected.
    node: Option<usize>,
    /// Open tree nodes.
    open: HashSet<usize>,
    /// The Fields selection last followed (or set from here).
    synced: Option<(TagId, u32)>,
    /// A tree node to hand to the Fields lens next frame.
    to_fields: Option<usize>,
    scroll_grid: bool,
    scroll_tree: bool,
    go_to: String,
    go_error: Option<String>,
    find: String,
    find_mode: usize,
    hits: Vec<usize>,
    hit_len: usize,
    find_note: Option<String>,
    big: bool,
    diff: bool,
    /// The change runs **‹ change** and **change ›** walk and **Changes**
    /// lists, and the tag and edit they were read at.
    changes: Vec<(u32, u32)>,
    changes_for: Option<(TagId, u64)>,
    bookmarks: Vec<Bookmark>,
    /// The inspector row being typed into, and its text.
    edit: Option<(Reading, String)>,
    note: Option<String>,
}

impl BytesView {
    fn selection(&self) -> (u32, u32) {
        (self.cursor.min(self.anchor), self.cursor.max(self.anchor))
    }

    fn sel_len(&self) -> u32 {
        let (lo, hi) = self.selection();
        hi - lo + 1
    }

    /// Put the cursor at `offset` with `len` bytes selected.
    fn select(&mut self, offset: u32, len: u32) {
        let last = self.map.size.saturating_sub(1);
        self.cursor = offset.min(last);
        self.anchor = offset.saturating_add(len.max(1) - 1).min(last);
        self.high = true;
        self.run += 1;
        self.edit = None;
        self.scroll_grid = true;
    }

    fn rebuild(&mut self, doc: &TagDoc, id: TagId) {
        let shape = doc.shape_rev();
        let rev = doc.rev();
        let fresh = match self.built {
            Some((t, s, r)) if t == id && s == shape => {
                !self.stale && (r == rev || self.map.nodes.len() > SMALL_MAP)
            }
            _ => false,
        };
        if fresh {
            return;
        }
        let same_tag = self.built.is_some_and(|(t, ..)| t == id);
        self.map = ByteMap::build(doc, id);
        self.built = Some((id, shape, rev));
        self.stale = false;
        if !same_tag {
            *self = BytesView {
                map: std::mem::take(&mut self.map),
                built: self.built,
                bookmarks: std::mem::take(&mut self.bookmarks),
                find: std::mem::take(&mut self.find),
                find_mode: self.find_mode,
                big: self.big,
                diff: self.diff,
                ..BytesView::default()
            };
            self.high = true;
            // The root's fields open.
            self.open.extend((0..self.map.nodes.len()).filter(|&i| self.map.nodes[i].depth == 0));
        } else if self.node.is_some_and(|n| n >= self.map.nodes.len()) {
            self.node = None;
        }
    }

    /// Follow the Fields lens's selected row, and hand it the node picked
    /// here.
    pub fn sync(&mut self, doc: &TagDoc, id: TagId, panel: &mut PanelState) {
        self.rebuild(doc, id);
        if let Some(i) = self.to_fields.take() {
            self.synced = select_in_fields(&self.map, doc, id, i, panel).or(self.synced);
            return;
        }
        // **Show bytes** on a list: go to its shown element.
        if panel.open_bytes.take()
            && let Some(e) = panel.bytes.as_ref().filter(|e| e.tag == id)
            && self.map.in_tag(e.at)
        {
            let (at, len) = (e.at, e.layout.size);
            if let Some(i) = (0..self.map.nodes.len())
                .find(|&i| self.map.nodes[i].kind == NodeKind::Element && self.map.nodes[i].address == at)
            {
                self.open.insert(i);
                self.reveal(i);
            }
            self.select(self.map.offset(at), len);
            return;
        }
        let Some(s) = panel.selected.as_ref().filter(|s| s.tag == id) else {
            return;
        };
        if self.synced == Some((id, s.address)) || !self.map.in_tag(s.address) {
            return;
        }
        self.synced = Some((id, s.address));
        let Some(i) = self.map.leaf_at(s.address) else {
            return;
        };
        self.reveal(i);
        let (address, len) = (self.map.nodes[i].address, self.map.nodes[i].len);
        self.select(self.map.offset(address), len);
    }

    /// Open the tree down to node `i` and select it.
    fn reveal(&mut self, i: usize) {
        for a in self.map.ancestors(i) {
            if a != i {
                self.open.insert(a);
            }
        }
        self.node = Some(i);
        self.scroll_tree = true;
    }

    /// Select node `i` in the tree and the grid, and in Fields next frame.
    fn pick_node(&mut self, i: usize) {
        self.reveal(i);
        self.scroll_tree = false;
        let (address, len) = (self.map.nodes[i].address, self.map.nodes[i].len);
        if self.map.in_tag(address) {
            self.select(self.map.offset(address), len);
        }
        self.to_fields = Some(i);
    }

    /// Select the byte at `offset` (from a click or the keys) and the
    /// field it belongs to.
    fn pick_byte(&mut self, offset: u32, extend: bool) {
        self.cursor = offset.min(self.map.size.saturating_sub(1));
        if !extend {
            self.anchor = self.cursor;
        }
        self.high = true;
        self.run += 1;
        self.edit = None;
        let a = self.map.base + self.cursor;
        if let Some(i) = self.map.leaf_at(a)
            && self.node != Some(i)
        {
            self.reveal(i);
            self.to_fields = Some(i);
        }
    }

    fn go(&mut self, offset: u32) {
        let len = match self.map.leaf_at(self.map.base + offset) {
            Some(i) if self.map.nodes[i].address == self.map.base + offset => self.map.nodes[i].len,
            _ => 1,
        };
        if let Some(i) = self.map.leaf_at(self.map.base + offset) {
            self.reveal(i);
            self.to_fields = Some(i);
        }
        self.select(offset, len);
    }

    /// Select the field, element or data bytes a path names (`path#data`
    /// for a data reference's bytes), in the tree, the grid and Fields.
    /// Whether the path names a node whose bytes are in the tag.
    pub fn select_path(&mut self, path: &FieldPath) -> bool {
        match self.map.by_field_path(path) {
            Some(i) if self.map.in_tag(self.map.nodes[i].address) => {
                self.pick_node(i);
                true
            }
            _ => false,
        }
    }

    /// The node the path bar, the inspector and the Descriptor / Data
    /// switch speak of: the tree's pick, else the field under the cursor.
    fn current(&self) -> Option<usize> {
        self.node.or_else(|| self.map.leaf_at(self.map.base + self.cursor))
    }

    /// The selection as a [`FieldAddr`], for Fields, Changes and Back.
    pub fn selected_addr(&self, doc: &TagDoc) -> Option<FieldAddr> {
        let tag = self.map.tag?;
        self.map.addr(self.current()?, byte_map::region_of(doc, tag))
    }

    /// The change runs, read again after an edit (`byte_map::change_runs`).
    fn refresh_changes(&mut self, doc: &TagDoc, id: TagId) {
        if self.changes_for != Some((id, doc.rev())) {
            self.changes = byte_map::change_runs(doc, &self.map);
            self.changes_for = Some((id, doc.rev()));
        }
    }

    /// Go to the next change run (`forward`) or the one before, and its
    /// field. Whether there was one.
    fn step_change(&mut self, forward: bool) -> bool {
        let Some((o, n)) = byte_map::step_change(&self.changes, self.cursor, forward) else {
            return false;
        };
        if let Some(i) = self.map.leaf_at(self.map.base + o) {
            self.reveal(i);
            self.to_fields = Some(i);
        }
        self.select(o, n);
        true
    }
}

/// Make node `i` the Fields lens's selected row and open its lists there.
/// The `(tag, address)` it selected.
fn select_in_fields(map: &ByteMap, doc: &TagDoc, id: TagId, i: usize, panel: &mut PanelState) -> Option<(TagId, u32)> {
    let mut k = i;
    match map.nodes.get(i)?.kind {
        NodeKind::Field => {}
        // A payload is its data field's.
        NodeKind::Payload => k = map.by_path(&map.nodes[i].path)?,
        // An element is its first field.
        NodeKind::Element if map.nodes[i].has_children(i) => k = i + 1,
        NodeKind::Element => return None,
    }
    let n = &map.nodes[k];
    let layout = n.layout.clone()?;
    let prefix = n.path.strip_suffix(n.label.as_str()).unwrap_or_default().to_owned();
    panel.selected = Some(Selected {
        tag: id,
        at: n.element,
        layout: layout.clone(),
        address: n.address,
        prefix,
        path: n.path.clone(),
        shape: doc.shape_rev(),
        origin: doc.element_origin(id, n.element).ok(),
    });
    // The keys act on the row the form shows selected, as a click there.
    if let Ok((_, _, f)) = tag_api::resolve(doc, id, &n.path) {
        crate::ui::interact::pick_field(id, &n.path, matches!(f.kind, tags::registry::Kind::Block(_)));
    }
    panel.bytes = Some(Element { tag: id, at: n.element, layout });
    if let Ok(focus) = tag_api::field_focus(doc, id, &n.path) {
        panel.focus_field(id, focus);
    }
    Some((id, n.address))
}

/// A tone's band behind the bytes, and its legend swatch.
fn tone_colour(t: Tone) -> [f32; 4] {
    match t {
        Tone::Number => theme::BYTES_NUMBER,
        Tone::Choice => theme::BYTES_CHOICE,
        Tone::Text => theme::BYTES_TEXT,
        Tone::Reference => theme::BYTES_REFERENCE,
        Tone::Pointer => theme::BYTES_POINTER,
        Tone::Payload => theme::BYTES_PAYLOAD,
        Tone::Pad => theme::BYTES_PAD,
        Tone::Unknown => theme::BYTES_UNKNOWN,
    }
}

fn with_alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

fn set_clipboard(ui: &Ui, text: &str) {
    crate::ui::console::copy_text(ui, text);
}

fn clipboard(ui: &Ui) -> Option<String> {
    ui.with_bound_context(|| {
        // SAFETY: copy the clipboard's NUL-terminated text while the context
        // is bound, before the next clipboard call.
        let ptr = unsafe { sys::igGetClipboardText() };
        (!ptr.is_null()).then(|| unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
    })
}

/// The lens: the toolbar, the legend, then the field tree, the grid and
/// the inspector side by side. `extra` draws below the inspector (the
/// field's details and the tag's data).
pub fn draw(
    ui: &Ui,
    app: &App,
    v: &mut BytesView,
    id: TagId,
    fonts: &Fonts,
    actions: &mut Vec<Action>,
    extra: impl FnOnce(&mut Vec<Action>),
) {
    let doc = app.shown_tags();
    if v.map.size == 0 {
        ui.text_disabled("This tag has no bytes here.");
        return;
    }
    let refusal = byte_map::refusal(doc, id, app.browsing().is_some());
    toolbar(ui, doc, v, id);
    legend(ui, v, refusal);
    v.refresh_changes(doc, id);
    path_bar(ui, doc, v, id);
    data_switch(ui, v);
    let code = ui.push_font(fonts.code);
    let cw = ui.calc_text_size("0")[0];
    code.pop();
    // Offset, 16 cells of three with a gap after eight, a gap, 16 ASCII.
    let grid_w = cw * (10.0 + 3.0 * ROW as f32 + 1.0 + 2.0 + ROW as f32) + 16.0;
    let [w, h] = ui.content_region_avail();
    let side = ((w - grid_w) / 2.0).clamp(150.0, 380.0);
    theme::inset_pane(ui, "##bytes-tree", [side, h], || tree(ui, doc, v, id, fonts));
    ui.same_line();
    theme::fixed_pane(ui, "##bytes-grid", [grid_w.min((w - 2.0 * side).max(240.0)), h], || {
        grid(ui, doc, v, id, fonts, cw, refusal, actions);
    });
    ui.same_line();
    theme::inset_pane(ui, "##bytes-inspector", [0.0, h], || {
        inspector(ui, doc, v, id, fonts, refusal, actions);
        extra(actions);
    });
}

/// The path bar: the selection's crumbs (a list with its count, an element
/// by index and title, the field), each selecting its node; at the right
/// **Copy path** and the change steps, counted as Changes counts them.
fn path_bar(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId) {
    let crumbs = v.current().map(|i| v.map.crumbs(doc, id, i)).unwrap_or_default();
    let mut picked = None;
    if crumbs.is_empty() {
        controls::readout(ui, "Nothing selected", Some(theme::FAINT));
    }
    for (k, c) in crumbs.iter().enumerate() {
        if k > 0 {
            ui.same_line();
            controls::readout(ui, "\u{203a}", Some(theme::FAINT));
            ui.same_line();
        }
        if controls::ghost(ui, &c.text, &format!("bytes-crumb-{k}")) {
            picked = Some(c.node);
        }
    }
    let n = v.changes.len();
    let steps = ["\u{2039} change", "change \u{203a}"];
    let words = format!("{n} {}", if n == 1 { "change" } else { "changes" });
    let room = ui.calc_text_size(&words)[0]
        + steps.iter().map(|s| ui.calc_text_size(s)[0] + 16.0).sum::<f32>()
        + ui.calc_text_size(icon::COPY)[0]
        + 64.0;
    let right = ui.cursor_pos()[0] + ui.content_region_avail()[0];
    ui.same_line_with_pos((right - room).max(ui.cursor_pos()[0]));
    if controls::ghost(ui, icon::COPY, "bytes-copy-path")
        && let Some(addr) = v.selected_addr(doc)
    {
        set_clipboard(ui, addr.path.as_str());
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Copy path");
    }
    ui.same_line();
    controls::readout(ui, &words, Some(theme::DIM));
    for (k, s) in steps.iter().enumerate() {
        ui.same_line();
        let forward = k == 1;
        let none = byte_map::step_change(&v.changes, v.cursor, forward).is_none();
        let _off = ui.begin_disabled_with_cond(none);
        if controls::ghost(ui, s, &format!("bytes-change-{k}")) {
            v.step_change(forward);
        }
    }
    if let Some(i) = picked {
        v.pick_node(i);
    }
}

/// A data reference has two places: its descriptor (size and pointer) and
/// its bytes. The switch shows for a data field or its bytes and moves the
/// selection between them.
fn data_switch(ui: &Ui, v: &mut BytesView) {
    let Some(i) = v.current() else {
        return;
    };
    let Some(other) = v.map.data_pair(i) else {
        return;
    };
    let on_data = v.map.nodes[i].kind == NodeKind::Payload;
    let payload = if on_data { i } else { other };
    let data = format!("Data {} bytes", crate::ui::library::grouped(v.map.nodes[payload].len as usize));
    ui.align_text_to_frame_padding();
    controls::readout(ui, "Showing", Some(theme::DIM));
    ui.same_line();
    let Some(pick) = controls::segmented(ui, &["Descriptor", &data], "bytes-data-switch", usize::from(on_data)) else {
        return;
    };
    let field = if on_data { other } else { i };
    let to = if pick == 1 { payload } else { field };
    if v.map.in_tag(v.map.nodes[to].address) {
        v.pick_node(to);
    } else {
        v.note = Some("the data's bytes lie outside this tag's bytes: tag.bytes reads them as path#data".to_owned());
    }
}

fn toolbar(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId) {
    ui.set_next_item_width(150.0);
    if ui
        .input_text("##bytes-goto", &mut v.go_to)
        .hint("Go to: 0x40, +10, parts[1]")
        .enter_returns_true(true)
        .build()
    {
        match byte_map::go_to(&v.map, v.cursor, &v.go_to) {
            Ok(o) => {
                v.go_error = None;
                v.go(o);
            }
            Err(e) => v.go_error = Some(e),
        }
    }
    ui.same_line();
    let modes: Vec<&str> = FindMode::ALL.iter().map(|m| m.label()).collect();
    ui.set_next_item_width(80.0);
    if ui.combo_simple_string("##bytes-find-as", &mut v.find_mode, &modes) {
        v.hits.clear();
    }
    ui.same_line();
    ui.set_next_item_width(170.0);
    let enter = ui
        .input_text("##bytes-find", &mut v.find)
        .hint("Find hex, text or a value")
        .enter_returns_true(true)
        .build();
    ui.same_line();
    let again = controls::ghost(ui, &format!("{} Find", icon::SEARCH), "bytes-find-go");
    // Enter finds anew; the button finds once, then steps to the next.
    if enter || again && v.hits.is_empty() {
        find(doc, v, id);
        if let Some(&first) = v.hits.iter().find(|&&h| h >= v.cursor as usize).or(v.hits.first()) {
            v.find_note = Some(format!("{} of {}", v.hits.partition_point(|&x| x < first) + 1, v.hits.len()));
            v.select(first as u32, v.hit_len as u32);
        }
    } else if again {
        step_hit(v, true);
    }
    if !v.hits.is_empty() {
        ui.same_line();
        if controls::ghost(ui, "Previous", "bytes-find-prev") {
            step_hit(v, false);
        }
        ui.same_line();
        if controls::ghost(ui, "Next", "bytes-find-next") {
            step_hit(v, true);
        }
    }
    if let Some(note) = &v.find_note {
        ui.same_line();
        controls::readout(ui, note, None);
    }
    ui.same_line();
    controls::toggle(ui, "Changes", "bytes-diff", &mut v.diff);
    ui.same_line();
    controls::toggle(ui, "Big-endian", "bytes-big", &mut v.big);
    ui.same_line();
    if controls::ghost(ui, "Bookmark", "bytes-bookmark") {
        let (lo, _) = v.selection();
        let label = match v.map.leaf_at(v.map.base + lo) {
            Some(i) => v.map.nodes[i].path.clone(),
            None => format!("+{lo:#x}"),
        };
        v.bookmarks.push(Bookmark { tag: id, offset: lo, len: v.sel_len(), label });
    }
    if let Some(e) = &v.go_error {
        ui.text_colored(theme::WARN, e);
    }
}

fn find(doc: &TagDoc, v: &mut BytesView, id: TagId) {
    v.hits.clear();
    let mode = FindMode::ALL[v.find_mode.min(FindMode::ALL.len() - 1)];
    let needle = match byte_map::needle(doc, mode, &v.find, v.big) {
        Ok(n) => n,
        Err(e) => {
            v.find_note = Some(e);
            return;
        }
    };
    let Some(hay) = doc.read(id, v.map.base, v.map.size) else {
        return;
    };
    v.hits = byte_map::find_all(&hay, &needle, HITS);
    v.hit_len = needle.len();
    v.find_note = Some(match v.hits.len() {
        0 => "Not found".into(),
        HITS => format!("{HITS}+ found"),
        n => format!("{n} found"),
    });
}

fn step_hit(v: &mut BytesView, forward: bool) {
    if let Some(h) = byte_map::next_hit(&v.hits, v.cursor as usize, forward) {
        let k = v.hits.partition_point(|&x| x < h);
        v.find_note = Some(format!("{} of {}", k + 1, v.hits.len()));
        v.select(h as u32, v.hit_len as u32);
    }
}

fn legend(ui: &Ui, v: &BytesView, refusal: Option<&str>) {
    let list = ui.get_window_draw_list();
    for (k, t) in Tone::ALL.into_iter().enumerate() {
        if k > 0 {
            ui.same_line();
        }
        let p = ui.cursor_screen_pos();
        let s = ui.text_line_height();
        list.add_rect(p, [p[0] + s, p[1] + s], with_alpha(tone_colour(t), 0.55)).filled(true).build();
        ui.dummy([s, s]);
        ui.same_line();
        ui.text_disabled(t.word());
    }
    let (lo, hi) = v.selection();
    let mut line = format!("{} bytes · selected +{lo:#x}", v.map.size);
    if hi > lo {
        line.push_str(&format!("..+{hi:#x} ({} bytes)", hi - lo + 1));
    }
    ui.text_disabled(line);
    if v.map.truncated {
        ui.same_line();
        ui.text_colored(theme::WARN, format!("· the map stops at {} fields", byte_map::MAX_NODES));
    }
    if let Some(why) = refusal {
        ui.same_line();
        ui.text_colored(theme::WARN, format!("· read-only: {why}"));
    }
    if let Some(note) = &v.note {
        ui.same_line();
        ui.text_colored(theme::WARN, format!("· {note}"));
    }
}

/// The rows the tree shows: every node whose ancestors are open.
fn visible(map: &ByteMap, open: &HashSet<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < map.nodes.len() {
        out.push(i);
        i = if map.nodes[i].has_children(i) && !open.contains(&i) { map.nodes[i].end } else { i + 1 };
    }
    out
}

fn tree(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId, fonts: &Fonts) {
    if v.map.nodes.is_empty() {
        ui.text_wrapped("No definition describes this tag's fields: its bytes are shown unclaimed.");
        return;
    }
    let rows = visible(&v.map, &v.open);
    let pitch = ui.text_line_height_with_spacing();
    if v.scroll_tree
        && let Some(n) = v.node
        && let Some(k) = rows.iter().position(|&r| r == n)
    {
        let y = k as f32 * pitch - ui.window_size()[1] * 0.4;
        ui.set_scroll_y(y.max(0.0));
        v.scroll_tree = false;
    }
    let mut toggle = None;
    let mut picked = None;
    for k in ListClipper::new(rows.len()).items_height(pitch).begin(ui).iter() {
        let i = rows[k];
        let n = &v.map.nodes[i];
        ui.set_cursor_pos_x(4.0 + f32::from(n.depth) * 10.0);
        if n.has_children(i) {
            // A drawn triangle (the fonts have no disclosure glyph): down
            // while the node is open, right while it is shut.
            let p = ui.cursor_screen_pos();
            let h = ui.text_line_height();
            ui.dummy([h * 0.8, h]);
            let (cx, cy, r) = (p[0] + h * 0.4, p[1] + h * 0.5, h * 0.22);
            let dl = ui.get_window_draw_list();
            if v.open.contains(&i) {
                dl.add_triangle([cx - r, cy - r * 0.6], [cx + r, cy - r * 0.6], [cx, cy + r * 0.8], theme::FAINT).filled(true).build();
            } else {
                dl.add_triangle([cx - r * 0.6, cy - r], [cx - r * 0.6, cy + r], [cx + r * 0.8, cy], theme::FAINT).filled(true).build();
            }
            if ui.is_item_clicked() {
                toggle = Some(i);
            }
        } else {
            let p = ui.cursor_screen_pos();
            let s = ui.text_line_height() * 0.5;
            ui.get_window_draw_list()
                .add_rect([p[0] + 2.0, p[1] + s * 0.5], [p[0] + 2.0 + s, p[1] + s * 1.5], tone_colour(n.tone()))
                .filled(true)
                .build();
            ui.dummy([ui.text_line_height() * 0.8, ui.text_line_height()]);
        }
        ui.same_line();
        // An element reads by its index and title (`12 reticle_sniper`), as
        // the path bar does; a field by its name and value.
        let label = if n.kind == NodeKind::Element {
            v.map.words(doc, id, i)
        } else {
            let value = byte_map::value_text(doc, id, n);
            if value.is_empty() { n.label.clone() } else { format!("{}  {value}", n.label) }
        };
        let bold = (n.kind == NodeKind::Element).then(|| ui.push_font(fonts.bold));
        if ui.selectable_config(format!("{label}##bytes-node-{i}")).selected(v.node == Some(i)).build() {
            picked = Some(i);
        }
        drop(bold);
        if ui.is_item_hovered() {
            ui.set_item_tooltip(format!("{} · {} · +{:#x}", n.path, n.type_label(), v.map.offset(n.address)));
            if ui.is_mouse_double_clicked(MouseButton::Left) && n.has_children(i) {
                toggle = Some(i);
            }
        }
    }
    if let Some(i) = toggle
        && !v.open.remove(&i)
    {
        v.open.insert(i);
    }
    if let Some(i) = picked {
        v.pick_node(i);
    }
}

/// The byte under the mouse on a row drawn at `origin`, from the hex or
/// the ASCII columns.
fn byte_under(mouse: [f32; 2], origin: [f32; 2], cw: f32) -> Option<u32> {
    let x = mouse[0] - origin[0];
    let hex0 = 10.0 * cw;
    let hex_w = 3.0 * ROW as f32 * cw + cw;
    let ascii0 = hex0 + hex_w + 2.0 * cw;
    if x >= hex0 && x < hex0 + hex_w {
        let mut c = ((x - hex0) / (3.0 * cw)) as u32;
        if x - hex0 > 3.0 * cw * 8.0 + cw {
            c = (((x - hex0 - cw) / (3.0 * cw)) as u32).max(8);
        }
        return Some(c.min(ROW - 1));
    }
    if x >= ascii0 && x < ascii0 + ROW as f32 * cw {
        return Some((((x - ascii0) / cw) as u32).min(ROW - 1));
    }
    None
}

fn cell_x(origin: [f32; 2], cw: f32, k: u32) -> f32 {
    origin[0] + 10.0 * cw + 3.0 * cw * k as f32 + if k >= 8 { cw } else { 0.0 }
}

#[allow(clippy::too_many_arguments)]
fn grid(
    ui: &Ui,
    doc: &TagDoc,
    v: &mut BytesView,
    id: TagId,
    fonts: &Fonts,
    cw: f32,
    refusal: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let _code = ui.push_font(fonts.code);
    let rows = v.map.size.div_ceil(ROW) as usize;
    let line = ui.text_line_height();
    let pitch = line + ui.clone_style().item_spacing()[1];
    if v.scroll_grid {
        let y = (v.cursor / ROW) as f32 * pitch - ui.window_size()[1] * 0.4;
        ui.set_scroll_y(y.max(0.0));
        v.scroll_grid = false;
    }
    let focused = ui.is_window_focused();
    if focused {
        ui.set_next_frame_want_capture_keyboard(true);
        keys(ui, doc, v, id, refusal, actions);
    }
    if !ui.is_mouse_down(MouseButton::Left) {
        v.dragging = false;
    }
    let (lo, hi) = v.selection();
    let list = ui.get_window_draw_list();
    let mouse = ui.io().mouse_pos();
    let ascii0 = 10.0 * cw + 3.0 * ROW as f32 * cw + cw + 2.0 * cw;
    let mut clicked: Option<(u32, bool)> = None;
    let mut dragged = None;
    let mut double = None;
    for r in ListClipper::new(rows).items_height(pitch).begin(ui).iter() {
        let start = r as u32 * ROW;
        let n = ROW.min(v.map.size - start);
        let a0 = v.map.base + start;
        let Some(now) = doc.read(id, a0, n) else {
            ui.dummy([ascii0 + ROW as f32 * cw, line]);
            continue;
        };
        let file = if v.diff { doc.read_source(id, a0, n) } else { None };
        let origin = ui.cursor_screen_pos();
        ui.invisible_button(format!("##bytes-row-{r}"), [ascii0 + ROW as f32 * cw, line]);
        let hovered = ui.is_item_hovered();
        // While a drag holds the row it began on, the others are found by
        // the mouse's height.
        let under = mouse[1] >= origin[1] && mouse[1] < origin[1] + pitch;
        if v.dragging
            && under
            && ui.is_mouse_down(MouseButton::Left)
            && let Some(k) = byte_under(mouse, origin, cw).filter(|&k| k < n)
        {
            dragged = Some(start + k);
        }
        if hovered && let Some(k) = byte_under(mouse, origin, cw).filter(|&k| k < n) {
            if ui.is_mouse_clicked(MouseButton::Left) {
                clicked = Some((start + k, ui.io().key_shift()));
            }
            if ui.is_mouse_double_clicked(MouseButton::Left) {
                double = Some(start + k);
            }
            if let Some(i) = v.map.leaf_at(a0 + k) {
                let node = &v.map.nodes[i];
                ui.set_item_tooltip(format!(
                    "{} · {} · {}",
                    node.path,
                    node.type_label(),
                    byte_map::value_text(doc, id, node)
                ));
            }
        }
        list.add_text(origin, theme::FAINT, format!("{start:08x}"));
        let mut last_leaf = None;
        for k in 0..n {
            let off = start + k;
            let a = a0 + k;
            let x = cell_x(origin, cw, k);
            let ax = origin[0] + ascii0 + cw * k as f32;
            let leaf = v.map.leaf_at(a);
            if let Some(i) = leaf {
                // Neighbouring fields alternate in strength so each stands out.
                let strong = i % 2 == 0;
                let c = with_alpha(tone_colour(v.map.nodes[i].tone()), if strong { 0.30 } else { 0.18 });
                list.add_rect([x - cw * 0.5, origin[1]], [x + cw * 2.5, origin[1] + line], c).filled(true).build();
                list.add_rect([ax, origin[1]], [ax + cw, origin[1] + line], c).filled(true).build();
                if last_leaf != Some(i) && v.map.nodes[i].address == a {
                    // A field starts: a rule on its left.
                    list.add_line([x - cw * 0.5, origin[1]], [x - cw * 0.5, origin[1] + line], theme::FAINT).build();
                }
                if v.map.element_starts(a) {
                    list.add_line([x - cw * 0.5, origin[1]], [x - cw * 0.5, origin[1] + line], theme::ACCENT)
                        .thickness(2.0)
                        .build();
                }
            }
            last_leaf = leaf;
            let hit = !v.hits.is_empty() && {
                let p = v.hits.partition_point(|&h| h <= off as usize);
                p > 0 && (off as usize) < v.hits[p - 1] + v.hit_len
            };
            if hit {
                let c = with_alpha(theme::WARN, 0.35);
                list.add_rect([x - cw * 0.5, origin[1]], [x + cw * 2.5, origin[1] + line], c).filled(true).build();
            }
            if off >= lo && off <= hi {
                let c = with_alpha(theme::ACCENT, 0.45);
                list.add_rect([x - cw * 0.5, origin[1]], [x + cw * 2.5, origin[1] + line], c).filled(true).build();
                list.add_rect([ax, origin[1]], [ax + cw, origin[1] + line], c).filled(true).build();
            }
            if off == v.cursor && focused {
                let cx = if v.high { x } else { x + cw };
                list.add_line([cx, origin[1] + line - 1.0], [cx + cw, origin[1] + line - 1.0], theme::TEXT)
                    .thickness(2.0)
                    .build();
            }
            let b = now[k as usize];
            let changed = file.is_some_and(|f| f[k as usize] != b);
            let ink = if changed {
                theme::WARN
            } else if leaf.is_none() {
                theme::FAINT
            } else {
                theme::TEXT
            };
            list.add_text([x, origin[1]], ink, format!("{b:02x}"));
            list.add_text([ax, origin[1]], ink, byte_map::printable(b).to_string());
        }
    }
    if let Some((off, extend)) = clicked {
        v.dragging = true;
        v.pick_byte(off, extend);
    } else if let Some(off) = dragged
        && off != v.cursor
    {
        v.pick_byte(off, true);
    }
    if let Some(off) = double {
        follow(doc, v, id, off, actions);
    }
}

/// A double click on a reference opens its tag; on a block or data pair
/// it goes to the elements or bytes.
fn follow(doc: &TagDoc, v: &mut BytesView, id: TagId, off: u32, actions: &mut Vec<Action>) {
    let Some(i) = v.map.leaf_at(v.map.base + off) else {
        return;
    };
    let n = v.map.nodes[i].clone();
    if let Some(t) = n.target
        && v.map.in_tag(t)
    {
        v.open.insert(i);
        v.go(v.map.offset(t));
        return;
    }
    if let Some(bytes) = doc.read(id, n.address, n.len)
        && let Some(target) = byte_map::reference_target(doc, &n, &bytes)
    {
        actions.push(Action::Tag(TagAction::Select(target)));
    }
}

/// The grid's keys: arrows and pages move (Shift extends), hex digits
/// type over the cursor's nibble, Cmd+C copies the selection as hex and
/// Cmd+V writes hex at the cursor.
fn keys(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId, refusal: Option<&str>, actions: &mut Vec<Action>) {
    let io = ui.io();
    let shift = io.key_shift();
    let cmd = io.key_super() || io.key_ctrl();
    let last = v.map.size.saturating_sub(1) as i64;
    let page = (ui.window_size()[1] / ui.text_line_height_with_spacing()).max(1.0) as i64 * ROW as i64;
    let moves = [
        (Key::LeftArrow, -1),
        (Key::RightArrow, 1),
        (Key::UpArrow, -(ROW as i64)),
        (Key::DownArrow, ROW as i64),
        (Key::PageUp, -page),
        (Key::PageDown, page),
    ];
    for (key, d) in moves {
        if ui.is_key_pressed(key) {
            let to = (v.cursor as i64 + d).clamp(0, last) as u32;
            v.pick_byte(to, shift);
            v.scroll_grid = true;
        }
    }
    if ui.is_key_pressed(Key::Home) {
        v.pick_byte(v.cursor - v.cursor % ROW, shift);
    }
    if ui.is_key_pressed(Key::End) {
        v.pick_byte((v.cursor - v.cursor % ROW + ROW - 1).min(last as u32), shift);
    }
    if ui.is_key_pressed(Key::Escape) {
        v.anchor = v.cursor;
    }
    let (lo, hi) = v.selection();
    if cmd && ui.is_key_pressed(Key::C) {
        if let Some(b) = doc.read(id, v.map.base + lo, hi - lo + 1) {
            set_clipboard(ui, &byte_map::hex_text(&b));
        }
        return;
    }
    if cmd && ui.is_key_pressed(Key::V) {
        if let Some(text) = clipboard(ui) {
            match byte_map::parse_hex(&text) {
                Ok(b) => write_at(v, id, lo, b, None, refusal, actions),
                Err(e) => v.note = Some(format!("Paste takes hex: {e}")),
            }
        }
        return;
    }
    if cmd || refusal.is_some() {
        return;
    }
    let digits = [
        Key::Key0, Key::Key1, Key::Key2, Key::Key3, Key::Key4, Key::Key5, Key::Key6, Key::Key7,
        Key::Key8, Key::Key9, Key::A, Key::B, Key::C, Key::D, Key::E, Key::F,
    ];
    for (d, key) in digits.into_iter().enumerate() {
        if !ui.is_key_pressed(key) {
            continue;
        }
        let a = v.map.base + v.cursor;
        let Some(old) = doc.read(id, a, 1) else {
            return;
        };
        let new = byte_map::type_nibble(old[0], v.high, d as u8);
        let run = v.run;
        let (cursor, high) = (v.cursor, v.high);
        write_at(v, id, cursor, vec![new], Some(0xb17e_0000_0000_0000 | run), refusal, actions);
        // Keep the run: typing moves the cursor without starting a new step.
        if high {
            v.high = false;
        } else {
            v.high = true;
            v.cursor = (cursor + 1).min(last as u32);
            v.anchor = v.cursor;
        }
        v.run = run;
        return;
    }
}

/// Write `bytes` at `offset` (cut at the tag's end) through the tag
/// editor: one undo step, or merged by `merge`.
fn write_at(
    v: &mut BytesView,
    id: TagId,
    offset: u32,
    mut bytes: Vec<u8>,
    merge: Option<u64>,
    refusal: Option<&str>,
    actions: &mut Vec<Action>,
) {
    if let Some(why) = refusal {
        v.note = Some(why.to_owned());
        return;
    }
    bytes.truncate(v.map.size.saturating_sub(offset) as usize);
    if bytes.is_empty() {
        return;
    }
    let a = v.map.base + offset;
    if v.map
        .leaves_in(a, bytes.len() as u32)
        .any(|i| matches!(v.map.nodes[i].tone(), Tone::Pointer))
    {
        v.stale = true;
    }
    let label = byte_map::write_label(&v.map, a);
    actions.push(Action::Tag(byte_map::write(id, a, bytes, label, merge)));
    if merge.is_none() {
        actions.push(Action::Tag(TagAction::Seal));
    }
    v.note = None;
}

fn inspector(
    ui: &Ui,
    doc: &TagDoc,
    v: &mut BytesView,
    id: TagId,
    fonts: &Fonts,
    refusal: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let (lo, hi) = v.selection();
    let base = v.map.base;
    // The field the cursor is in.
    if let Some(i) = v.map.leaf_at(base + v.cursor) {
        let n = v.map.nodes[i].clone();
        let bold = ui.push_font(fonts.bold);
        ui.text_wrapped(&n.path);
        bold.pop();
        ui.text_disabled(format!("{} · +{:#x} · {} bytes", n.type_label(), v.map.offset(n.address), n.len));
        let value = byte_map::value_text(doc, id, &n);
        // The whole value, wrapped, never cut; Copy takes all of it.
        if !value.is_empty() {
            ui.text_wrapped(&value);
            if controls::ghost(ui, &format!("{} Copy value", icon::COPY), "bytes-copy-value") {
                set_clipboard(ui, &value);
            }
        }
        if let Some(values) = byte_map::values(doc, id, &n) {
            three_values(ui, &values);
        }
        if let Some(t) = n.target
            && v.map.in_tag(t)
        {
            let what = if n.count == 1 { "element" } else { "elements" };
            let words = match n.field().map(|f| &f.kind) {
                Some(tags::registry::Kind::Data) => format!("Go to the {} bytes", n.count),
                _ => format!("Go to the {} {what}", n.count),
            };
            if controls::ghost(ui, &words, "bytes-follow-pair") {
                v.open.insert(i);
                v.go(v.map.offset(t));
            }
        }
        if let Some(bytes) = doc.read(id, n.address, n.len)
            && let Some(target) = byte_map::reference_target(doc, &n, &bytes)
        {
            let name = doc.tag(target).map_or_else(String::new, |t| t.name.clone());
            if controls::ghost(ui, &format!("Open {name}"), "bytes-open-ref") {
                actions.push(Action::Tag(TagAction::Select(target)));
            }
        }
        if controls::ghost(ui, "Show in Fields", "bytes-select-field") {
            v.pick_node(i);
        }
        ui.separator();
    }
    // The cursor read as every type.
    let at = base + lo;
    let room = (hi - lo + 1).max(8).min(v.map.size - lo);
    let bytes = doc.read(id, at, room.min(256)).unwrap_or_default();
    ui.text_disabled(format!("At +{lo:#x}, {}", if v.big { "big-endian" } else { "little-endian" }));
    let mut commit = None;
    let mut cancel = false;
    for r in Reading::ALL {
        let _id = ui.push_id(r.label());
        ui.text_disabled(format!("{:<9}", r.label()));
        ui.same_line_with_pos(80.0);
        let text = if r == Reading::Text {
            byte_map::read_as(r, &bytes[..(hi - lo + 1).min(bytes.len() as u32) as usize], v.big)
        } else {
            byte_map::read_in(doc, r, &bytes, v.big)
        };
        let editing = matches!(&v.edit, Some((er, _)) if *er == r);
        match v.edit.as_mut().filter(|_| editing) {
            Some((_, buf)) => {
                ui.set_next_item_width(-1.0);
                if ui.input_text("##bytes-edit", buf).enter_returns_true(true).build() {
                    commit = Some((r, buf.clone()));
                }
                if ui.is_key_pressed(Key::Escape) {
                    cancel = true;
                }
            }
            None => {
                let shown = text.clone().unwrap_or_else(|| "-".into());
                if ui.selectable_config(&shown).build() && refusal.is_none() && text.is_some() {
                    let start = if r == Reading::Angle { shown.trim_end_matches('°').to_owned() } else { shown };
                    v.edit = Some((r, start));
                }
                if ui.is_item_hovered() {
                    ui.set_item_tooltip(match refusal {
                        Some(why) => why.to_owned(),
                        None => format!("Click to write the bytes as {}", r.label()),
                    });
                }
            }
        }
    }
    if cancel {
        v.edit = None;
    }
    if let Some((r, text)) = commit {
        let room = if r == Reading::Text { (hi - lo + 1) as usize } else { 0 };
        match byte_map::write_in(doc, r, &text, v.big, room) {
            Ok(b) => {
                v.edit = None;
                write_at(v, id, lo, b, None, refusal, actions);
            }
            Err(e) => v.note = Some(e),
        }
    }
    // Copy the selection.
    if controls::ghost(ui, "Copy hex", "bytes-copy-hex")
        && let Some(b) = doc.read(id, at, hi - lo + 1)
    {
        set_clipboard(ui, &byte_map::hex_text(&b));
    }
    ui.same_line();
    if controls::ghost(ui, "Copy as C", "bytes-copy-c")
        && let Some(b) = doc.read(id, at, hi - lo + 1)
    {
        let name = v.map.leaf_at(at).map_or_else(|| "bytes".into(), |i| byte_map::c_name(&v.map.nodes[i].path));
        set_clipboard(ui, &byte_map::c_array(&b, &name));
    }
    ui.separator();
    bookmarks(ui, v, id);
    if v.diff {
        changes(ui, doc, v, id, refusal, actions);
    }
}

/// The field's Disc, Saved and Draft readings on one line: Saved in the
/// accent where a package changes it (edited), Draft in amber where it is
/// unsaved.
fn three_values(ui: &Ui, values: &byte_map::Values) {
    let none = "-";
    let disc = values.disc.as_deref().unwrap_or(none);
    let saved = values.saved.as_deref().unwrap_or(disc);
    let edited = saved != disc;
    let unsaved = values.draft != saved;
    let parts = [
        ("Disc", disc, theme::TEXT),
        ("Saved", saved, if edited { theme::ACCENT } else { theme::TEXT }),
        ("Draft", values.draft.as_str(), if unsaved { theme::WARN } else { theme::TEXT }),
    ];
    for (k, (word, value, tone)) in parts.into_iter().enumerate() {
        if k > 0 {
            ui.same_line();
        }
        controls::readout(ui, word, Some(theme::DIM));
        ui.same_line();
        let shown = controls::fit_text(ui, value, 90.0);
        controls::readout(ui, &shown, Some(tone));
        if shown != value {
            ui.set_item_tooltip(value);
        }
    }
}

fn bookmarks(ui: &Ui, v: &mut BytesView, id: TagId) {
    if !theme::fold(ui, "Bookmarks##bytes-bookmarks", true) {
        return;
    }
    let mut go = None;
    let mut remove = None;
    let mine: Vec<(usize, Bookmark)> =
        v.bookmarks.iter().cloned().enumerate().filter(|(_, b)| b.tag == id).collect();
    if mine.is_empty() {
        ui.text_disabled("Bookmark marks the selection to come back to.");
    }
    for (k, b) in mine {
        let _id = ui.push_id(k);
        if ui.selectable_config(format!("{}  +{:#x}", b.label, b.offset)).build() {
            go = Some((b.offset, b.len));
        }
        ui.same_line();
        if controls::ghost(ui, icon::CLOSE, "bytes-bookmark-remove") {
            remove = Some(k);
        }
    }
    if let Some((o, len)) = go {
        v.select(o, len);
    }
    if let Some(k) = remove {
        v.bookmarks.remove(k);
    }
}

/// The bytes changed from the loaded file, each run with **Revert**.
fn changes(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId, refusal: Option<&str>, actions: &mut Vec<Action>) {
    if !theme::fold(ui, "Changes from the file##bytes-changes", true) {
        return;
    }
    v.refresh_changes(doc, id);
    if v.changes.is_empty() {
        ui.text_disabled("No byte differs from the loaded file.");
        return;
    }
    ui.text_disabled(format!("{} changed runs", v.changes.len()));
    let mut go = None;
    let mut revert = None;
    for (k, &(o, n)) in v.changes.iter().take(CHANGES_SHOWN).enumerate() {
        let _id = ui.push_id(k);
        let name = v.map.leaf_at(v.map.base + o).map_or_else(|| format!("+{o:#x}"), |i| v.map.nodes[i].path.clone());
        if ui.selectable_config(format!("{name}  +{o:#x}, {n} bytes")).build() {
            go = Some((o, n));
        }
        if refusal.is_none() {
            ui.same_line();
            if controls::ghost(ui, &format!("{} Revert", icon::UNDO), "bytes-revert") {
                revert = Some((o, n));
            }
        }
    }
    if v.changes.len() > CHANGES_SHOWN {
        ui.text_disabled(format!("and {} more", v.changes.len() - CHANGES_SHOWN));
    }
    if let Some((o, n)) = go {
        v.select(o, n);
    }
    if let Some((o, n)) = revert
        && let Some(file) = doc.read_source(id, v.map.base + o, n)
    {
        write_at(v, id, o, file.to_vec(), None, refusal, actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_app(name: &str) -> (App, Temp) {
        let dir = std::env::temp_dir().join(format!("h2-editor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (app, ..) = crate::app::tag_tests::app(&dir);
        (app, Temp(dir))
    }

    #[test]
    fn the_tree_shows_open_nodes_only() {
        let (app, _t) = test_app("bytes-view-tree");
        let map = ByteMap::build(app.shown_tags(), crate::app::tag_tests::weap_id());
        let mut open = HashSet::new();
        // speed, flags, mode, parts (closed).
        assert_eq!(visible(&map, &open), [0, 1, 2, 3]);
        open.insert(3);
        assert_eq!(visible(&map, &open), [0, 1, 2, 3, 4, 7]);
        open.insert(7);
        assert_eq!(visible(&map, &open), [0, 1, 2, 3, 4, 7, 8, 9]);
    }

    #[test]
    fn a_click_finds_its_byte_in_both_columns() {
        let cw = 10.0;
        let o = [0.0, 0.0];
        assert_eq!(byte_under([100.0, 0.0], o, cw), Some(0));
        assert_eq!(byte_under([130.0, 0.0], o, cw), Some(1));
        // The ninth cell sits after the gap.
        assert_eq!(byte_under([cell_x(o, cw, 8) + 5.0, 0.0], o, cw), Some(8));
        assert_eq!(byte_under([cell_x(o, cw, 15) + 5.0, 0.0], o, cw), Some(15));
        let ascii0 = 10.0 * cw + 3.0 * 16.0 * cw + cw + 2.0 * cw;
        assert_eq!(byte_under([ascii0 + 35.0, 0.0], o, cw), Some(3));
        assert_eq!(byte_under([5.0, 0.0], o, cw), None, "the offset column");
    }

    #[test]
    fn a_tree_pick_selects_the_fields_row() {
        let (app, _t) = test_app("bytes-view-pick");
        let doc = app.shown_tags();
        let id = crate::app::tag_tests::weap_id();
        let mut v = BytesView::default();
        let mut panel = PanelState::default();
        v.sync(doc, id, &mut panel);
        let value = v.map.by_path("parts[1].value").unwrap();
        v.pick_node(value);
        assert_eq!(v.selection(), (0x10 + 0xc + 8, 0x10 + 0xc + 8 + 3));
        assert!(v.open.contains(&3) && v.open.contains(&7));
        v.sync(doc, id, &mut panel);
        let s = panel.selected.clone().unwrap();
        assert_eq!((s.address, s.prefix.as_str()), (crate::app::tag_tests::PARTS + 0xc + 8, "parts[1]."));
        // And the other way: a Fields pick moves the cursor.
        panel.selected = Some(Selected { address: crate::app::tag_tests::WEAP + 6, prefix: String::new(), ..s.clone() });
        v.sync(doc, id, &mut panel);
        assert_eq!(v.selection(), (6, 7));
        assert_eq!(v.node, v.map.by_path("mode"));
    }

    /// One selection: a Fields row selects its bytes, a path picked here
    /// (by its FieldAddr path) selects the Fields row, and back.
    #[test]
    fn a_fields_selection_is_the_bytes_range_and_back() {
        let (app, _t) = test_app("bytes-view-addr");
        let doc = app.shown_tags();
        let id = crate::app::tag_tests::weap_id();
        let mut v = BytesView::default();
        let mut panel = PanelState::default();
        v.sync(doc, id, &mut panel);
        assert!(v.select_path(&FieldPath::new("parts[1].value")));
        v.sync(doc, id, &mut panel);
        let s = panel.selected.clone().unwrap();
        assert_eq!(s.path, "parts[1].value");
        let addr = v.selected_addr(doc).unwrap();
        assert_eq!((addr.path.as_str(), addr.at, addr.len), ("parts[1].value", s.address, 4));
        assert_eq!(v.selection(), (addr.at - v.map.base, addr.at - v.map.base + 3));
        // A Fields pick of another row moves the range and the address.
        panel.selected = Some(Selected { address: crate::app::tag_tests::WEAP + 6, path: "mode".into(), prefix: String::new(), ..s });
        v.sync(doc, id, &mut panel);
        assert_eq!(v.selected_addr(doc).unwrap().path.as_str(), "mode");
        assert!(!v.select_path(&FieldPath::new("nothing")));
    }

    /// `path#data` selects a data reference's bytes, and the Descriptor /
    /// Data pair moves between them and the descriptor.
    #[test]
    fn hash_data_selects_the_payload() {
        let dir = std::env::temp_dir().join(format!("h2-editor-bytes-view-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _t = Temp(dir.clone());
        let app = crate::app::tag_data_tests::app_with_inner_data(&dir);
        let doc = app.shown_tags();
        let id = crate::app::tag_tests::weap_id();
        let mut v = BytesView::default();
        let mut panel = PanelState::default();
        v.sync(doc, id, &mut panel);
        assert!(v.select_path(&FieldPath::new("blob#data")));
        let at = crate::app::tag_data_tests::INNER - v.map.base;
        assert_eq!(v.selection(), (at, at + 5));
        let data = v.current().unwrap();
        assert_eq!(v.map.nodes[data].kind, NodeKind::Payload);
        assert_eq!(v.selected_addr(doc).unwrap().path.as_str(), "blob#data");
        // Fields selects the data field itself.
        v.sync(doc, id, &mut panel);
        assert_eq!(panel.selected.as_ref().map(|s| s.path.as_str()), Some("blob"));
        assert!(v.select_path(&FieldPath::new("blob")));
        assert_eq!(v.map.data_pair(v.current().unwrap()), Some(data));
        assert_eq!(v.selection(), (0x30, 0x37), "the descriptor");
    }
}
