//! The Bytes lens (docs/apps/studio/bytes-lens.md): a tag's bytes as a
//! structured hex editor. The field tree on the left and the hex grid in
//! the middle share one selection with the Tag data tab; every byte is
//! tinted by the kind of field it belongs to; the inspector on the right
//! reads the cursor as typed values and writes them back. Edits go
//! through the tag editor's own command (`app::byte_map::write`), so
//! Undo and Redo take them back. The model (the field map, readings,
//! find, go to, diff) is `app::byte_map`, which `tag.bytes` shares.
use std::collections::HashSet;
use std::ffi::CStr;

use dear_imgui_rs::{ChildFlags, Key, ListClipper, MouseButton, MouseCursor, StyleVar, Ui, WindowFlags, sys};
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
    /// The Tag data selection last followed (or set from here).
    synced: Option<(TagId, u32)>,
    /// A tree node to hand to the Tag data tab next frame.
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
    /// The field tree's width as its splitter left it (0: not dragged).
    tree_w: f32,
    /// The side pane shown where only one fits: 0 Structure, 1 Inspector.
    side: usize,
    /// Bytes on a grid row this frame: 16, or 8 where 16 do not fit.
    cols: u32,
    /// The byte under the pointer, for the column heads next frame.
    hover: Option<u32>,
    /// The grid's horizontal scroll, for its column heads.
    scroll_x: f32,
    /// The kinds of field this tag has, in legend order.
    tones: Vec<Tone>,
}

impl BytesView {
    /// Bytes on a grid row: 16 until the layout picks 8.
    fn cols(&self) -> u32 {
        if self.cols == 8 { 8 } else { ROW }
    }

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
        self.tones = tones_of(&self.map);
        if !same_tag {
            *self = BytesView {
                map: std::mem::take(&mut self.map),
                built: self.built,
                bookmarks: std::mem::take(&mut self.bookmarks),
                find: std::mem::take(&mut self.find),
                find_mode: self.find_mode,
                big: self.big,
                diff: self.diff,
                tree_w: self.tree_w,
                side: self.side,
                tones: std::mem::take(&mut self.tones),
                ..BytesView::default()
            };
            self.high = true;
            // The root's fields open.
            self.open.extend((0..self.map.nodes.len()).filter(|&i| self.map.nodes[i].depth == 0));
        } else if self.node.is_some_and(|n| n >= self.map.nodes.len()) {
            self.node = None;
        }
    }

    /// Follow the Tag data tab's selected row, and hand it the node picked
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

    /// Select node `i` in the tree and the grid, and in Tag data next frame.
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
    /// for a data reference's bytes), in the tree, the grid and Tag data.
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

    /// The selection as a [`FieldAddr`], for Tag data, Changes and Back.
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

/// Make node `i` the Tag data tab's selected row and open its lists there.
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

/// The kinds of field `map` has, in legend order: the legend names only
/// these.
fn tones_of(map: &ByteMap) -> Vec<Tone> {
    let mut seen = [false; Tone::ALL.len()];
    for (i, n) in map.nodes.iter().enumerate() {
        if n.kind != NodeKind::Element && !n.has_children(i) {
            let t = n.tone();
            if let Some(k) = Tone::ALL.iter().position(|&a| a == t) {
                seen[k] = true;
            }
        }
    }
    Tone::ALL.into_iter().zip(seen).filter_map(|(t, s)| s.then_some(t)).collect()
}

/// The gap between two panes, which the field tree's splitter takes.
const SPLIT: f32 = 5.0;
/// The field tree's width: before a drag, and its range.
const TREE_W: f32 = 240.0;
const TREE_MIN: f32 = 160.0;
const TREE_MAX: f32 = 420.0;
/// The inspector's width range.
const SIDE_MIN: f32 = 260.0;
const SIDE_MAX: f32 = 440.0;
/// The grid's inset from its pane's left edge.
const GRID_PAD: f32 = 8.0;
/// A key/value row of the inspector, and its copy button.
const KV_ROW: f32 = 22.0;
const KV_COPY: f32 = 20.0;
/// The key column of the inspector's tables.
const KV_KEY: f32 = 64.0;

/// Where a grid row's parts sit, from the row's left edge: the offset,
/// `cols` hex cells (a gap after the eighth) and the text column, in
/// whole characters of the code font.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geom {
    /// One character of the code font.
    cw: f32,
    /// Hex digits of the offset column.
    digits: u32,
    cols: u32,
}

impl Geom {
    fn hex0(self) -> f32 {
        (self.digits + 2) as f32 * self.cw
    }

    /// The x of cell `k`'s first digit.
    fn cell(self, k: u32) -> f32 {
        self.hex0() + 3.0 * self.cw * k as f32 + if k >= 8 { self.cw } else { 0.0 }
    }

    fn hex_w(self) -> f32 {
        3.0 * self.cw * self.cols as f32 + if self.cols > 8 { self.cw } else { 0.0 }
    }

    fn ascii0(self) -> f32 {
        self.hex0() + self.hex_w() + 2.0 * self.cw
    }

    fn width(self) -> f32 {
        self.ascii0() + self.cols as f32 * self.cw
    }

    /// The byte under `x` (from the row's left edge), in the hex or the
    /// text column.
    fn under(self, x: f32) -> Option<u32> {
        let (cw, hex0) = (self.cw, self.hex0());
        if x >= hex0 && x < hex0 + self.hex_w() {
            let mut c = ((x - hex0) / (3.0 * cw)) as u32;
            if self.cols > 8 && x - hex0 > 3.0 * cw * 8.0 + cw {
                c = (((x - hex0 - cw) / (3.0 * cw)) as u32).max(8);
            }
            return Some(c.min(self.cols - 1));
        }
        let a = self.ascii0();
        if x >= a && x < a + self.cols as f32 * cw {
            return Some((((x - a) / cw) as u32).min(self.cols - 1));
        }
        None
    }
}

/// Hex digits for offsets into `size` bytes: at least four, even.
fn offset_digits(size: u32) -> u32 {
    let bits = 32 - size.saturating_sub(1).leading_zeros();
    let need = bits.div_ceil(4).max(4);
    need + need % 2
}

/// How the panes share the lens's width.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Panes {
    /// The field tree, the grid and the inspector side by side.
    Three { tree: f32, grid: f32, side: f32 },
    /// The grid beside one side pane, Structure or Inspector.
    Two { grid: f32, side: f32 },
    /// The grid over one side pane.
    Stacked,
}

/// The panes for a lens `w` wide and the bytes a row: `need16` and
/// `need8` are the grid pane's widths at 16 and 8 bytes a row, `tree` the
/// width the splitter left (0 before a drag). The grid keeps its own
/// width; the tree and the inspector share the rest, and where both do not
/// fit one side pane is switched.
fn fit_panes(w: f32, need16: f32, need8: f32, tree: f32) -> (Panes, u32) {
    if w >= TREE_MIN + need16 + SIDE_MIN + 2.0 * SPLIT {
        let room = w - need16 - 2.0 * SPLIT;
        let dragged = tree > 0.0;
        let mut t = if dragged { tree } else { TREE_W }.clamp(TREE_MIN, TREE_MAX).min(room - SIDE_MIN);
        let side = (room - t).min(SIDE_MAX);
        let mut spare = room - t - side;
        if !dragged {
            let more = spare.min(TREE_MAX - t).max(0.0);
            t += more;
            spare -= more;
        }
        return (Panes::Three { tree: t, grid: need16 + spare, side }, 16);
    }
    for (need, cols) in [(need16, 16), (need8, 8)] {
        if w >= need + SIDE_MIN + SPLIT {
            return (Panes::Two { grid: need, side: w - need - SPLIT }, cols);
        }
    }
    (Panes::Stacked, if w >= need16 { 16 } else { 8 })
}

/// The part of a [`pane`] being drawn.
enum Part {
    /// The head strip, its screen rect `[x0, y0, x1, y1]`.
    Head([f32; 4]),
    Body,
}

/// The height of a pane's head strip.
fn head_h() -> f32 {
    theme::control_h() + 6.0
}

/// A pane of the lens: a head strip over a body that scrolls on its own,
/// `pad` its inset. `draw` draws each part.
fn pane(ui: &Ui, id: &str, size: [f32; 2], pad: [f32; 2], flags: WindowFlags, mut draw: impl FnMut(Part)) {
    let _flush = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    let pane_id = format!("##bytes-{id}");
    crate::theme::scroll_region(ui, &pane_id, size, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE, ChildFlags::NONE, "a pane: its head over its body", || {
            let [x, y] = ui.cursor_screen_pos();
            let w = ui.content_region_avail()[0];
            let hh = head_h();
            {
                let dl = ui.get_window_draw_list();
                dl.add_rect([x, y], [x + w, y + hh], theme::CHROME).filled(true).build();
                dl.add_line([x, y + hh - 0.5], [x + w, y + hh - 0.5], theme::RULE).build();
            }
            draw(Part::Head([x, y, x + w, y + hh]));
            ui.set_cursor_screen_pos([x, y + hh]);
            let _pad = ui.push_style_var(StyleVar::WindowPadding(pad));
            let body_id = format!("##bytes-{id}-body");
            crate::theme::scroll_region(ui, &body_id, [0.0, 0.0], flags, ChildFlags::ALWAYS_USE_WINDOW_PADDING, "the pane's body, which scrolls alone", || draw(Part::Body));
        });
}

/// A pane head's title: Medium, dim, on the strip's centre line.
fn head_title(ui: &Ui, fonts: &Fonts, r: [f32; 4], title: &str) {
    let _medium = ui.push_font(fonts.medium);
    let y = r[1] + ((r[3] - r[1] - ui.text_line_height()) * 0.5).round();
    ui.get_window_draw_list().add_text([r[0] + 10.0, y], theme::DIM, title);
}

/// The side pane's switch where only one side pane fits: Structure or
/// Inspector.
fn side_switch(ui: &Ui, v: &mut BytesView, r: [f32; 4]) {
    ui.set_cursor_screen_pos([r[0] + 6.0, r[1] + ((r[3] - r[1] - theme::control_h()) * 0.5).round()]);
    if let Some(i) = controls::segmented(ui, &["Structure", "Inspector"], "bytes-side", v.side) {
        v.side = i;
    }
}

/// The splitter between the field tree and the grid: a 1 pt rule that
/// widens under the pointer. How far it was dragged this frame.
fn splitter(ui: &Ui, h: f32) -> f32 {
    let [x, y] = ui.cursor_screen_pos();
    ui.invisible_button("##bytes-split", [SPLIT, h]);
    let (hot, active) = (ui.is_item_hovered(), ui.is_item_active());
    if hot || active {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
    }
    let mid = (x + SPLIT * 0.5).floor() + 0.5;
    theme::splitter_line(&ui.get_window_draw_list(), [mid, y], [mid, y + h], hot, active);
    if active { ui.io().mouse_delta()[0] } else { 0.0 }
}

/// A fixed rule between two panes, `size` its room.
fn pane_rule(ui: &Ui, size: [f32; 2]) {
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy(size);
    let dl = ui.get_window_draw_list();
    if size[0] >= size[1] {
        let mid = (y + size[1] * 0.5).floor() + 0.5;
        dl.add_line([x, mid], [x + size[0], mid], theme::RULE).build();
    } else {
        let mid = (x + size[0] * 0.5).floor() + 0.5;
        dl.add_line([mid, y], [mid, y + size[1]], theme::RULE).build();
    }
}

/// The lens: the toolbar, the path row, then the field tree, the grid and
/// the inspector in panes, and the status strip with the legend. `extra`
/// draws below the inspector (the field's details and the tag's data).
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
    let refusal = byte_map::refusal(doc, id);
    v.refresh_changes(doc, id);
    toolbar(ui, doc, v, id);
    path_row(ui, doc, v, id);
    let cw = {
        let _code = ui.push_font(fonts.code);
        ui.calc_text_size("0")[0]
    };
    let digits = offset_digits(v.map.size);
    let geom = |cols| Geom { cw, digits, cols };
    let scrollbar = ui.clone_style().scrollbar_size();
    let need = |cols| (geom(cols).width() + 2.0 * GRID_PAD + scrollbar).ceil();
    let [w, h] = ui.content_region_avail();
    let spacing_y = ui.clone_style().item_spacing()[1];
    // The panes, the item spacing after them and the status strip fill
    // the height left.
    let body = (h - FOOT_H - spacing_y).max(160.0).floor();
    let (panes, cols) = fit_panes(w, need(16), need(8), v.tree_w);
    v.cols = cols;
    let g = geom(cols);
    let inset = theme::space().window_padding;
    let mut extra = Some(extra);
    let mut inspector_pane = |ui: &Ui, v: &mut BytesView, size: [f32; 2], switched: bool, actions: &mut Vec<Action>| {
        pane(ui, "side", size, inset, WindowFlags::empty(), |part| match part {
            Part::Head(r) if switched => side_switch(ui, v, r),
            Part::Head(r) => head_title(ui, fonts, r, "Inspector"),
            Part::Body if switched && v.side == 0 => tree(ui, doc, v, id, fonts),
            Part::Body => {
                inspector(ui, doc, v, id, fonts, refusal, actions);
                if let Some(extra) = extra.take() {
                    extra(actions);
                }
            }
        });
    };
    match panes {
        Panes::Three { tree: tw, grid: gw, side } => {
            pane(ui, "tree", [tw, body], inset, WindowFlags::empty(), |part| match part {
                Part::Head(r) => head_title(ui, fonts, r, "Structure"),
                Part::Body => tree(ui, doc, v, id, fonts),
            });
            ui.same_line_with_spacing(0.0, 0.0);
            let d = splitter(ui, body);
            if d != 0.0 {
                v.tree_w = (tw + d).clamp(TREE_MIN, TREE_MAX);
            }
            ui.same_line_with_spacing(0.0, 0.0);
            grid_pane(ui, doc, v, id, fonts, g, [gw, body], refusal, actions);
            ui.same_line_with_spacing(0.0, 0.0);
            pane_rule(ui, [SPLIT, body]);
            ui.same_line_with_spacing(0.0, 0.0);
            inspector_pane(ui, v, [side, body], false, actions);
        }
        Panes::Two { grid: gw, side } => {
            grid_pane(ui, doc, v, id, fonts, g, [gw, body], refusal, actions);
            ui.same_line_with_spacing(0.0, 0.0);
            pane_rule(ui, [SPLIT, body]);
            ui.same_line_with_spacing(0.0, 0.0);
            inspector_pane(ui, v, [side, body], true, actions);
        }
        Panes::Stacked => {
            let gh = ((body - SPLIT) * 0.55).floor();
            // The grid, the rule and the side pane touch.
            let tight = ui.push_style_var(StyleVar::ItemSpacing([ui.clone_style().item_spacing()[0], 0.0]));
            grid_pane(ui, doc, v, id, fonts, g, [w, gh], refusal, actions);
            pane_rule(ui, [w, SPLIT]);
            drop(tight);
            inspector_pane(ui, v, [w, (body - gh - SPLIT).max(80.0)], true, actions);
        }
    }
    footer(ui, v, fonts);
}

/// The toolbar's placer: groups apart by a hairline, the controls of a
/// group close together, a group or a control that would cross the right
/// edge on a line of its own.
struct Flow {
    edge: f32,
    end: Option<f32>,
}

impl Flow {
    fn new(ui: &Ui) -> Self {
        Flow { edge: ui.cursor_screen_pos()[0] + ui.content_region_avail()[0], end: None }
    }

    /// Start a group `width` wide: after a hairline where it fits.
    fn group(&mut self, ui: &Ui, width: f32) {
        if let Some(end) = self.end
            && end + controls::strip_rule_width() + width <= self.edge
        {
            controls::strip_rule(ui);
        }
    }

    /// The next control of a group, `width` wide, `gap` after the last.
    fn next(&mut self, ui: &Ui, width: f32, gap: f32) {
        if let Some(end) = self.end
            && end + gap + width <= self.edge
        {
            ui.same_line_with_spacing(0.0, gap);
        }
    }

    /// The control just drawn ends the line so far.
    fn drew(&mut self, ui: &Ui) {
        self.end = Some(ui.item_rect_max()[0]);
    }
}

/// One toolbar of equal-height controls in three groups: navigate (Go
/// to), find (as what, the query, previous and next, the count), and the
/// display (Changes with its count and steps, Big-endian, Bookmark).
fn toolbar(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId) {
    let gap = theme::SEGMENT_GAP;
    let h = theme::control_h();
    let avail = ui.content_region_avail()[0].max(1.0);
    let spacing = ui.clone_style().item_spacing()[0];
    let mut flow = Flow::new(ui);

    // Navigate.
    let goto_w = 200.0_f32.min(avail);
    flow.group(ui, goto_w);
    ui.set_next_item_width(goto_w);
    if ui
        .input_text("##bytes-goto", &mut v.go_to)
        .hint("Go to 0x40, +10 or a path")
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
    if ui.is_item_hovered() {
        ui.set_item_tooltip("A hex offset (40, 0x40), a move (+10, -10), a tag address or a field path; Enter goes");
    }
    flow.drew(ui);

    // Find.
    let mode = v.find_mode.min(FindMode::ALL.len() - 1);
    let combo_w = 96.0;
    let find_w = 200.0_f32.min((avail - combo_w - gap).max(100.0));
    let note_w = v.find_note.as_deref().map_or(0.0, |n| spacing + ui.calc_text_size(n)[0]);
    flow.group(ui, combo_w + gap + find_w + 2.0 * (gap + h) + note_w);
    if let Some(_list) = theme::combo(ui, "bytes-find-as", &format!("as {}", FindMode::ALL[mode].label()), combo_w) {
        for (k, m) in FindMode::ALL.iter().enumerate() {
            if ui.selectable_config(format!("{}##bytes-find-as-{k}", m.label())).selected(k == mode).build() {
                v.find_mode = k;
                v.hits.clear();
                v.find_note = None;
            }
        }
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("What the query is: hex bytes, text or a value");
    }
    flow.drew(ui);
    flow.next(ui, find_w, gap);
    if theme::search(ui, "bytes-find", "Find hex, text or a value", &mut v.find, find_w) {
        // A new query: the old hits no longer answer it.
        v.hits.clear();
        v.find_note = None;
    }
    let enter = (ui.is_item_active() || ui.is_item_deactivated())
        && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
    flow.drew(ui);
    if enter {
        find(doc, v, id);
        if let Some(&first) = v.hits.iter().find(|&&h| h >= v.cursor as usize).or(v.hits.first()) {
            v.find_note = Some(format!("{} of {}", v.hits.partition_point(|&x| x < first) + 1, v.hits.len()));
            v.select(first as u32, v.hit_len as u32);
        }
    }
    // The steps find first when nothing is found yet, then move.
    let empty = v.find.trim().is_empty();
    for (k, (tip, dir)) in [("Previous match", theme::Chevron::Up), ("Next match (Enter in the field finds)", theme::Chevron::Down)]
        .into_iter()
        .enumerate()
    {
        flow.next(ui, h, gap);
        let off = theme::off_if(ui, empty, "Type something to find first");
        if theme::chevron_button(ui, &format!("bytes-find-{k}"), tip, dir) {
            if v.hits.is_empty() {
                find(doc, v, id);
            }
            step_hit(v, k == 1);
        }
        off.end();
        flow.drew(ui);
    }
    if let Some(note) = v.find_note.clone() {
        flow.next(ui, ui.calc_text_size(&note)[0], spacing);
        controls::readout(ui, &note, Some(theme::DIM));
        flow.drew(ui);
    }

    // Display: the changes, the byte order, a bookmark.
    let n = v.changes.len();
    let changes = if n == 0 { "Changes".to_owned() } else { format!("Changes {}", theme::thousands(n)) };
    let changes_w = theme::toggle_button_width(ui, Some(icon::DIFF), &changes);
    let order_w = theme::toggle_button_width(ui, None, "Big-endian");
    flow.group(ui, changes_w + 2.0 * (gap + h));
    controls::toggle_button(ui, Some(icon::DIFF), &changes, "bytes-diff", &mut v.diff);
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Mark each byte that differs from the loaded file and list the changed runs");
    }
    flow.drew(ui);
    for (k, (tip, dir)) in [("Previous change", theme::Chevron::Left), ("Next change", theme::Chevron::Right)]
        .into_iter()
        .enumerate()
    {
        let forward = k == 1;
        flow.next(ui, h, gap);
        let none = byte_map::step_change(&v.changes, v.cursor, forward).is_none();
        let off = theme::off_if(ui, none, if forward { "No next change" } else { "No previous change" });
        if theme::chevron_button(ui, &format!("bytes-change-{k}"), tip, dir) {
            v.step_change(forward);
        }
        off.end();
        flow.drew(ui);
    }
    flow.group(ui, order_w + gap + h);
    controls::toggle_button(ui, None, "Big-endian", "bytes-big", &mut v.big);
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Read and write the values most significant byte first");
    }
    flow.drew(ui);
    flow.next(ui, h, gap);
    if controls::tool(ui, icon::BOOKMARK_PLUS, "bytes-bookmark", false, false) {
        let (lo, _) = v.selection();
        let label = match v.map.leaf_at(v.map.base + lo) {
            Some(i) => v.map.nodes[i].path.clone(),
            None => format!("+{lo:#x}"),
        };
        v.bookmarks.push(Bookmark { tag: id, offset: lo, len: v.sel_len(), label });
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Bookmark the selection");
    }
    flow.drew(ui);
}

/// The path row: the selection's crumbs (a list with its count, an element
/// by index and title, the field), each selecting its node, then **Copy
/// path**; at the right, for a data reference, which of its two places is
/// shown.
fn path_row(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId) {
    let crumbs = v.current().map(|i| v.map.crumbs(doc, id, i)).unwrap_or_default();
    let x0 = ui.cursor_pos()[0];
    let avail = ui.content_region_avail()[0].max(1.0);
    let spacing = ui.clone_style().item_spacing()[0];
    let sep_w = ui.calc_text_size("\u{203a}")[0] + 2.0 * spacing;
    let copy_w = theme::control_h() + spacing;
    let switch = data_switch_parts(v);
    let switch_w = switch.as_ref().map_or(0.0, |(_, labels)| {
        ui.calc_text_size("Showing")[0] + spacing + controls::segmented_width(ui, labels) + 2.0 * spacing
    });
    // The switch keeps its place at the right while the crumbs leave it
    // room; else it takes the next line.
    let beside = switch_w > 0.0 && switch_w + 160.0 <= avail;
    let room = avail - copy_w - if beside { switch_w } else { 0.0 };
    let mut picked = None;
    ui.align_text_to_frame_padding();
    if crumbs.is_empty() {
        controls::readout(ui, "Nothing selected", Some(theme::FAINT));
    } else {
        let widths: Vec<f32> =
            crumbs.iter().map(|c| theme::action_width(ui, &c.text, theme::ButtonKind::Ghost)).collect();
        // Middle crumbs fold into "…" until the rest fits.
        let ellipsis_w = ui.calc_text_size(theme::ELLIPSIS)[0] + sep_w;
        let mut skip = 0;
        let total = |skip: usize| {
            let kept: f32 = widths.iter().enumerate().filter(|(k, _)| *k == 0 || *k > skip).map(|(_, w)| w).sum();
            let n = widths.len() - skip;
            kept + sep_w * n.saturating_sub(1) as f32 + if skip > 0 { ellipsis_w } else { 0.0 }
        };
        while skip + 2 < widths.len() && total(skip) > room {
            skip += 1;
        }
        let last = crumbs.len() - 1;
        for (k, c) in crumbs.iter().enumerate() {
            if k > 0 && k <= skip {
                if k == 1 {
                    ui.same_line();
                    controls::readout(ui, "\u{203a}", Some(theme::FAINT));
                    ui.same_line();
                    controls::readout(ui, theme::ELLIPSIS, Some(theme::FAINT));
                }
                continue;
            }
            if k > 0 {
                ui.same_line();
                controls::readout(ui, "\u{203a}", Some(theme::FAINT));
                ui.same_line();
            }
            // The last crumb is cut to the room left, whole on hover.
            let left = x0 + room - ui.cursor_pos()[0];
            let text = if k == last { controls::fit_text(ui, &c.text, (left - 16.0).max(24.0)) } else { c.text.clone() };
            if controls::ghost(ui, &text, &format!("bytes-crumb-{k}")) {
                picked = Some(c.node);
            }
            if text != c.text && ui.is_item_hovered() {
                ui.set_item_tooltip(&c.text);
            }
        }
    }
    ui.same_line_with_spacing(0.0, spacing);
    if controls::tool(ui, icon::COPY, "bytes-copy-path", false, false)
        && let Some(addr) = v.selected_addr(doc)
    {
        set_clipboard(ui, addr.path.as_str());
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Copy path");
    }
    if let Some((on_data, labels)) = switch {
        if beside {
            ui.same_line_with_pos(x0 + avail - switch_w + 2.0 * spacing);
        }
        data_switch(ui, v, on_data, &labels);
    }
    if let Some(i) = picked {
        v.pick_node(i);
    }
}

/// The Descriptor / Data switch's state for the current node: whether the
/// data's bytes are shown, and the two labels. None where the node is
/// not a data reference or its bytes.
fn data_switch_parts(v: &BytesView) -> Option<(bool, Vec<String>)> {
    let i = v.current()?;
    let other = v.map.data_pair(i)?;
    let on_data = v.map.nodes[i].kind == NodeKind::Payload;
    let payload = if on_data { i } else { other };
    let data = format!("Data {} bytes", crate::ui::library::grouped(v.map.nodes[payload].len as usize));
    Some((on_data, vec!["Descriptor".to_owned(), data]))
}

/// A data reference has two places: its descriptor (size and pointer) and
/// its bytes. The switch moves the selection between them.
fn data_switch(ui: &Ui, v: &mut BytesView, on_data: bool, labels: &[String]) {
    let Some(i) = v.current() else {
        return;
    };
    let Some(other) = v.map.data_pair(i) else {
        return;
    };
    controls::readout(ui, "Showing", Some(theme::DIM));
    ui.same_line();
    let options: Vec<&str> = labels.iter().map(String::as_str).collect();
    let Some(pick) = controls::segmented(ui, &options, "bytes-data-switch", usize::from(on_data)) else {
        return;
    };
    let (field, payload) = if on_data { (other, i) } else { (i, other) };
    let to = if pick == 1 { payload } else { field };
    if v.map.in_tag(v.map.nodes[to].address) {
        v.pick_node(to);
    } else {
        v.note = Some("the data's bytes lie outside this tag's bytes: tag.bytes reads them as path#data".to_owned());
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

/// The status strip's height.
const FOOT_H: f32 = theme::ROW_H_COMPACT;

/// The status strip under the panes: the size and the selection, then any
/// note (a refused edit, a bad Go to, a cut map), and at the right the
/// legend of the tints, only the kinds this tag has.
fn footer(ui: &Ui, v: &BytesView, fonts: &Fonts) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let h = FOOT_H;
    let _caption = ui.push_font(fonts.caption);
    let line = ui.text_line_height();
    let ty = y + ((h - line) * 0.5).round();
    let dl = ui.get_window_draw_list();
    dl.add_line([x - 10.0, y + 0.5], [x + w + 10.0, y + 0.5], theme::RULE).build();
    let (lo, hi) = v.selection();
    let mut status = format!("{} bytes \u{b7} +{lo:#x}", crate::ui::library::grouped(v.map.size as usize));
    if hi > lo {
        status.push_str(&format!("..+{hi:#x}, {} bytes", hi - lo + 1));
    }
    let status = theme::fit(ui, &status, w);
    dl.add_text([x, ty], theme::DIM, &status);
    let mut at = x + ui.calc_text_size(&status)[0];
    let truncated = v.map.truncated.then(|| format!("the map stops at {} fields", byte_map::MAX_NODES));
    let notes: Vec<&str> = [v.go_error.as_deref(), v.note.as_deref(), truncated.as_deref()].into_iter().flatten().collect();
    // The legend: a swatch and a word each, packed from the right.
    let swatch = (line * 0.6).round();
    let item_w = |t: &Tone| swatch + 4.0 + ui.calc_text_size(t.word())[0];
    let legend_gap = 12.0;
    let mut tips = Vec::new();
    let note = notes.join(" \u{b7} ");
    let note_w = if note.is_empty() { 0.0 } else { ui.calc_text_size(&note)[0] + 16.0 };
    let mut legend_room = (x + w - at - note_w - 16.0).max(0.0);
    let mut shown = Vec::new();
    for (k, t) in v.tones.iter().enumerate() {
        let more = v.tones.len() - k - 1;
        let tail = if more > 0 { legend_gap + ui.calc_text_size(&format!("+{more}"))[0] } else { 0.0 };
        let need = item_w(t) + if shown.is_empty() { 0.0 } else { legend_gap };
        if need + tail > legend_room {
            tips = v.tones[k..].iter().map(|t| t.word()).collect();
            break;
        }
        legend_room -= need;
        shown.push(*t);
    }
    let more = (!tips.is_empty()).then(|| format!("+{}", tips.len()));
    let legend_w: f32 = shown.iter().map(item_w).sum::<f32>()
        + legend_gap * shown.len().saturating_sub(1) as f32
        + more.as_ref().map_or(0.0, |m| ui.calc_text_size(m)[0] + if shown.is_empty() { 0.0 } else { legend_gap });
    let mut lx = x + w - legend_w;
    for t in &shown {
        let sy = y + ((h - swatch) * 0.5).round();
        dl.add_rect([lx, sy], [lx + swatch, sy + swatch], with_alpha(tone_colour(*t), 0.75))
            .rounding(theme::control_r(2.0))
            .filled(true)
            .build();
        dl.add_text([lx + swatch + 4.0, ty], theme::FAINT, t.word());
        lx += item_w(t) + legend_gap;
    }
    let more_at = lx;
    if let Some(m) = &more {
        dl.add_text([lx, ty], theme::FAINT, m);
    }
    // The note between, cut to its room and whole on hover.
    let mut note_rect = None;
    if !note.is_empty() {
        at += 16.0;
        let room = (x + w - legend_w - 16.0 - at).max(0.0);
        let cut = theme::fit(ui, &note, room);
        dl.add_text([at, ty], theme::WARN, &cut);
        if cut != note {
            note_rect = Some(([at, y], [room, h]));
        }
    }
    drop(dl);
    if let Some((p, s)) = note_rect {
        ui.set_cursor_screen_pos(p);
        ui.invisible_button("##bytes-note", s);
        if ui.is_item_hovered() {
            ui.set_item_tooltip(&note);
        }
    }
    if let Some(m) = &more {
        ui.set_cursor_screen_pos([more_at, y]);
        ui.invisible_button("##bytes-legend-more", [ui.calc_text_size(m)[0].max(1.0), h]);
        if ui.is_item_hovered() {
            ui.set_item_tooltip(tips.join(", "));
        }
    }
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, h]);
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

/// The field tree: a row a node, a list's elements under it; a field's
/// row is its tint, its name and its value, cut to the pane.
fn tree(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId, fonts: &Fonts) {
    if v.map.nodes.is_empty() {
        controls::note(ui, "No definition describes this tag's fields: its bytes are shown unclaimed.", Some(theme::DIM));
        return;
    }
    let rows = visible(&v.map, &v.open);
    let line = ui.text_line_height();
    let pitch = theme::ROW_H_COMPACT;
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([ui.clone_style().item_spacing()[0], 0.0]));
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
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    for k in ListClipper::new(rows.len()).items_height(pitch).begin(ui).iter() {
        let i = rows[k];
        let n = &v.map.nodes[i];
        let indent = f32::from(n.depth) * 12.0;
        let [x, y] = ui.cursor_screen_pos();
        let mark = x + indent + 2.0;
        let selected = v.node == Some(i);
        if ui
            .selectable_config(format!("##bytes-node-{i}"))
            .selected(selected)
            .size([0.0, pitch])
            .build()
        {
            // A click on the chevron opens or shuts the node; elsewhere it
            // selects the node.
            if n.has_children(i) && ui.io().mouse_pos()[0] < mark + 14.0 {
                toggle = Some(i);
            } else {
                picked = Some(i);
            }
        }
        let hovered = ui.is_item_hovered();
        if hovered {
            ui.set_item_tooltip(format!("{} \u{b7} {} \u{b7} +{:#x}", n.path, n.type_label(), v.map.offset(n.address)));
            if ui.is_mouse_double_clicked(MouseButton::Left) && n.has_children(i) && ui.io().mouse_pos()[0] >= mark + 14.0 {
                toggle = Some(i);
            }
        }
        let dl = ui.get_window_draw_list();
        let cy = y + pitch * 0.5;
        if n.has_children(i) {
            let dir = if v.open.contains(&i) { theme::Chevron::Down } else { theme::Chevron::Right };
            theme::chevron(&dl, [mark + 5.0, cy], dir, 6.0, if hovered { theme::TEXT } else { theme::DIM });
        } else {
            let s = 7.0;
            dl.add_rect([mark + 2.0, cy - s * 0.5], [mark + 2.0 + s, cy + s * 0.5], with_alpha(tone_colour(n.tone()), 0.8))
                .rounding(theme::control_r(2.0))
                .filled(true)
                .build();
        }
        drop(dl);
        let tx = mark + 16.0;
        let ty = y + ((pitch - line) * 0.5).round();
        // An element reads by its index and title (`12 reticle_sniper`), as
        // the path bar does; a field by its name and value.
        let (name, value) = if n.kind == NodeKind::Element {
            (v.map.words(doc, id, i), String::new())
        } else {
            (n.label.clone(), byte_map::structure_value_text(doc, id, n))
        };
        let room = (right - tx - 4.0).max(0.0);
        let bold = (n.kind == NodeKind::Element).then(|| ui.push_font(fonts.bold));
        let shown = theme::fit(ui, &name, room);
        let name_w = ui.calc_text_size(&shown)[0];
        ui.get_window_draw_list().add_text([tx, ty], theme::TEXT, &shown);
        drop(bold);
        let vx = tx + name_w + 8.0;
        if !value.is_empty() && vx + 24.0 < right {
            let cut = theme::fit(ui, &value, right - vx - 4.0);
            ui.get_window_draw_list().add_text([vx, ty], theme::DIM, &cut);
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

/// The grid's pane: its head names the columns (`00` to `0f` over the
/// cells, `0` to `f` over the text), the column under the pointer lit;
/// the rows scroll below it.
#[allow(clippy::too_many_arguments)]
fn grid_pane(
    ui: &Ui,
    doc: &TagDoc,
    v: &mut BytesView,
    id: TagId,
    fonts: &Fonts,
    g: Geom,
    size: [f32; 2],
    refusal: Option<&str>,
    actions: &mut Vec<Action>,
) {
    pane(ui, "grid", size, [GRID_PAD, 0.0], WindowFlags::HORIZONTAL_SCROLLBAR, |part| match part {
        Part::Head(r) => {
            let x = r[0] + GRID_PAD - v.scroll_x;
            let _code = ui.push_font(fonts.code);
            let ty = r[1] + ((r[3] - r[1] - ui.text_line_height()) * 0.5).round();
            let dl = ui.get_window_draw_list();
            let _clip = dl.push_clip_rect([r[0], r[1]], [r[2], r[3]], true);
            let cursor_col = v.cursor % g.cols;
            let hover_col = v.hover.map(|h| h % g.cols);
            let ink = |k: u32| {
                if hover_col == Some(k) {
                    theme::TEXT
                } else if cursor_col == k {
                    theme::DIM
                } else {
                    theme::FAINT
                }
            };
            for k in 0..g.cols {
                dl.add_text([x + g.cell(k), ty], ink(k), format!("{k:02x}"));
                dl.add_text([x + g.ascii0() + g.cw * k as f32, ty], ink(k), format!("{k:x}"));
            }
        }
        Part::Body => {
            grid(ui, doc, v, id, fonts, g, refusal, actions);
            v.scroll_x = ui.scroll_x();
        }
    });
}

/// The byte under the mouse on a row drawn at `origin`, from the hex or
/// the text columns.
fn byte_under(mouse: [f32; 2], origin: [f32; 2], g: Geom) -> Option<u32> {
    g.under(mouse[0] - origin[0])
}

#[allow(clippy::too_many_arguments)]
fn grid(
    ui: &Ui,
    doc: &TagDoc,
    v: &mut BytesView,
    id: TagId,
    fonts: &Fonts,
    g: Geom,
    refusal: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let _code = ui.push_font(fonts.code);
    let cols = g.cols;
    let cw = g.cw;
    let rows = v.map.size.div_ceil(cols) as usize;
    let line = ui.text_line_height();
    // Every row the same height, the text on its centre line.
    let pitch = (line + 6.0).round();
    let text_dy = ((pitch - line) * 0.5).round();
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    if v.scroll_grid {
        let y = (v.cursor / cols) as f32 * pitch - ui.window_size()[1] * 0.4;
        ui.set_scroll_y(y.max(0.0));
        v.scroll_grid = false;
    }
    let focused = ui.is_window_focused();
    if focused {
        ui.set_next_frame_want_capture_keyboard(true);
        keys(ui, doc, v, id, pitch, refusal, actions);
    }
    if !ui.is_mouse_down(MouseButton::Left) {
        v.dragging = false;
    }
    v.hover = None;
    let (lo, hi) = v.selection();
    let list = ui.get_window_draw_list();
    let mouse = ui.io().mouse_pos();
    let [wx, _] = ui.window_pos();
    let ww = ui.window_size()[0];
    let ascii0 = g.ascii0();
    let mut clicked: Option<(u32, bool)> = None;
    let mut dragged = None;
    let mut double = None;
    let cells_key = ui.get_id("##bytes-cells").raw();
    for r in ListClipper::new(rows).items_height(pitch).begin(ui).iter() {
        let start = r as u32 * cols;
        let n = cols.min(v.map.size - start);
        let a0 = v.map.base + start;
        let origin = ui.cursor_screen_pos();
        let Some(now) = doc.read(id, a0, n) else {
            ui.dummy([g.width(), pitch]);
            continue;
        };
        let file = if v.diff { doc.read_source(id, a0, n) } else { None };
        ui.invisible_button(format!("##bytes-row-{r}"), [g.width(), pitch]);
        let hovered = ui.is_item_hovered();
        let (top, bottom) = (origin[1], origin[1] + pitch);
        // A faint stripe on every other row.
        if r % 2 == 1 {
            list.add_rect([wx, top], [wx + ww, bottom], theme::white(0.025)).filled(true).build();
        }
        // While a drag holds the row it began on, the others are found by
        // the mouse's height.
        let under = mouse[1] >= top && mouse[1] < bottom;
        if v.dragging
            && under
            && ui.is_mouse_down(MouseButton::Left)
            && let Some(k) = byte_under(mouse, origin, g).filter(|&k| k < n)
        {
            dragged = Some(start + k);
        }
        let mut hover_k = None;
        if hovered && let Some(k) = byte_under(mouse, origin, g).filter(|&k| k < n) {
            hover_k = Some(k);
            v.hover = Some(start + k);
            if ui.is_mouse_clicked(MouseButton::Left) {
                clicked = Some((start + k, ui.io().key_shift()));
            }
            if ui.is_mouse_double_clicked(MouseButton::Left) {
                double = Some(start + k);
            }
            if let Some(i) = v.map.leaf_at(a0 + k) {
                let node = &v.map.nodes[i];
                ui.set_item_tooltip(format!(
                    "{} \u{b7} {} \u{b7} {}",
                    node.path,
                    node.type_label(),
                    byte_map::value_text(doc, id, node)
                ));
            }
        }
        let cursor_row = v.cursor / cols == r as u32;
        let offset_ink = if cursor_row || hovered { theme::DIM } else { theme::FAINT };
        list.add_text([origin[0], top + text_dy], offset_ink, format!("{start:0w$x}", w = g.digits as usize));
        // The rules between the offset, the cells and the text.
        let rule = theme::RULE;
        let r1 = (origin[0] + g.hex0() - cw).floor() + 0.5;
        let r2 = (origin[0] + g.hex0() + g.hex_w() + 0.5 * cw).floor() + 0.5;
        list.add_line([r1, top], [r1, bottom], rule).build();
        list.add_line([r2, top], [r2, bottom], rule).build();
        let mut last_leaf = None;
        for k in 0..n {
            let off = start + k;
            let a = a0 + k;
            let x = origin[0] + g.cell(k);
            let ax = origin[0] + ascii0 + cw * k as f32;
            let cell = ([x - cw * 0.5, top], [x + cw * 2.5, bottom]);
            let text_cell = ([ax, top], [ax + cw, bottom]);
            let fill = |c: [f32; 4]| {
                list.add_rect(cell.0, cell.1, c).filled(true).build();
                list.add_rect(text_cell.0, text_cell.1, c).filled(true).build();
            };
            let leaf = v.map.leaf_at(a);
            if let Some(i) = leaf {
                // A quiet tint per kind; neighbouring fields alternate in
                // strength so each stands apart.
                fill(with_alpha(tone_colour(v.map.nodes[i].tone()), if i % 2 == 0 { 0.15 } else { 0.08 }));
                if last_leaf != Some(i) && v.map.nodes[i].address == a {
                    // A field starts: a hairline on its left.
                    let lx = (x - cw * 0.5).floor() + 0.5;
                    list.add_line([lx, top + 3.0], [lx, bottom - 3.0], theme::RULE_STRONG).build();
                }
                if v.map.element_starts(a) {
                    let lx = (x - cw * 0.5).floor() + 0.5;
                    list.add_line([lx, top], [lx, bottom], with_alpha(theme::ACCENT, 0.8)).thickness(1.5).build();
                }
            }
            last_leaf = leaf;
            let hit = !v.hits.is_empty() && {
                let p = v.hits.partition_point(|&h| h <= off as usize);
                p > 0 && (off as usize) < v.hits[p - 1] + v.hit_len
            };
            if hit {
                fill(with_alpha(theme::WARN, 0.28));
            }
            let selected = off >= lo && off <= hi;
            if selected {
                fill(with_alpha(theme::ACCENT, 0.30));
            }
            let outline = |c: [f32; 4]| {
                for (a, b) in [cell, text_cell] {
                    list.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], c).rounding(theme::control_r(2.0)).build();
                }
            };
            if off == v.cursor {
                outline(if focused { theme::ACCENT } else { theme::RULE_STRONG });
                if focused {
                    let cx = if v.high { x } else { x + cw };
                    list.add_line([cx, bottom - 3.0], [cx + cw, bottom - 3.0], theme::TEXT).thickness(1.5).build();
                }
            } else {
                // The hover outline eases in and out (theme::motion).
                let key = theme::motion::salted(cells_key, off as u32);
                if hover_k == Some(k) || theme::motion::live(key) {
                    let t = theme::motion::hover_key(ui, key, hover_k == Some(k));
                    outline(theme::faded(theme::BOX_HOVER, t));
                }
            }
            let b = now[k as usize];
            let changed = file.is_some_and(|f| f[k as usize] != b);
            let ink = if changed {
                theme::WARN
            } else if selected {
                theme::TEXT
            } else if leaf.is_none() {
                theme::FAINT
            } else if b == 0 {
                theme::DIM
            } else {
                theme::TEXT
            };
            list.add_text([x, top + text_dy], ink, format!("{b:02x}"));
            list.add_text([ax, top + text_dy], ink, byte_map::printable(b).to_string());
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
/// Cmd+V writes hex at the cursor. `pitch` is a row's height.
fn keys(ui: &Ui, doc: &TagDoc, v: &mut BytesView, id: TagId, pitch: f32, refusal: Option<&str>, actions: &mut Vec<Action>) {
    let io = ui.io();
    let shift = io.key_shift();
    let cmd = io.key_super() || io.key_ctrl();
    let cols = v.cols();
    let last = v.map.size.saturating_sub(1) as i64;
    let page = (ui.window_size()[1] / pitch).max(1.0) as i64 * cols as i64;
    let moves = [
        (Key::LeftArrow, -1),
        (Key::RightArrow, 1),
        (Key::UpArrow, -(cols as i64)),
        (Key::DownArrow, cols as i64),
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
        v.pick_byte(v.cursor - v.cursor % cols, shift);
    }
    if ui.is_key_pressed(Key::End) {
        v.pick_byte((v.cursor - v.cursor % cols + cols - 1).min(last as u32), shift);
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

/// What a click on a [`kv_row`] did.
#[derive(Default)]
struct KvHit {
    /// The value was clicked.
    value: bool,
    /// Its copy button was.
    copy: bool,
}

/// One row of the inspector's key/value tables: `key` dim at the left,
/// `value` in the code font against the right (wrapping from the value
/// column when longer than a line, never cut), a copy button at the
/// right edge. `tip` is the value's tooltip.
fn kv_row(ui: &Ui, fonts: &Fonts, id: &str, key: &str, value: &str, tone: [f32; 4], tip: Option<&str>) -> KvHit {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(KV_KEY + KV_COPY + 40.0);
    let area = w - KV_KEY - KV_COPY - 6.0;
    let (cw, line) = {
        let _code = ui.push_font(fonts.code);
        (ui.calc_text_size("0")[0], ui.text_line_height())
    };
    let per = ((area / cw).floor() as usize).max(4);
    let chars: Vec<char> = value.chars().collect();
    let lines: Vec<String> = if chars.is_empty() { vec![String::new()] } else { chars.chunks(per).map(|c| c.iter().collect()).collect() };
    let h = KV_ROW.max(lines.len() as f32 * line + 6.0);
    let mut hit = KvHit::default();
    ui.set_cursor_screen_pos([x + KV_KEY, y]);
    hit.value = ui.invisible_button(format!("##bytes-kv-{id}"), [area, h]);
    let hovered = ui.is_item_hovered();
    if hovered && let Some(t) = tip {
        ui.set_item_tooltip(t);
    }
    {
        let dl = ui.get_window_draw_list();
        if hovered {
            dl.add_rect([x - 4.0, y], [x + w, y + h], theme::HOVER).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
        }
        let ky = y + ((KV_ROW - ui.text_line_height()) * 0.5).round();
        dl.add_text([x, ky], theme::DIM, theme::fit(ui, key, KV_KEY - 8.0));
        let _code = ui.push_font(fonts.code);
        let vy = y + ((KV_ROW - line) * 0.5).round();
        if lines.len() == 1 {
            let tw = ui.calc_text_size(&lines[0])[0];
            dl.add_text([x + KV_KEY + area - tw, vy], tone, &lines[0]);
        } else {
            for (k, l) in lines.iter().enumerate() {
                dl.add_text([x + KV_KEY, vy + k as f32 * line], tone, l);
            }
        }
    }
    ui.set_cursor_screen_pos([x + w - KV_COPY, y + ((KV_ROW - KV_COPY) * 0.5).round()]);
    hit.copy = theme::icon_button_sized(ui, icon::COPY, &format!("bytes-kv-copy-{id}"), &format!("Copy {key}"), false, KV_COPY);
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, h]);
    hit
}

/// The inspector: the field under the cursor, the cursor read as every
/// type, then the bookmarks and the changes, each a section.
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
    if let Some(i) = v.map.leaf_at(base + v.cursor)
        && theme::fold(ui, "Field##bytes-field", true)
    {
        let n = v.map.nodes[i].clone();
        {
            let _bold = ui.push_font(fonts.bold);
            ui.text_wrapped(&n.path);
        }
        controls::readout(
            ui,
            &format!("{} \u{b7} +{:#x} \u{b7} {} bytes", n.type_label(), v.map.offset(n.address), n.len),
            Some(theme::FAINT),
        );
        let value = byte_map::value_text(doc, id, &n);
        // The whole value, wrapped, never cut; Copy takes all of it.
        if !value.is_empty() && kv_row(ui, fonts, "value", "Value", &value, theme::TEXT, None).copy {
            set_clipboard(ui, &value);
        }
        if let Some(values) = byte_map::values(doc, id, &n) {
            three_values(ui, fonts, &values);
        }
        let mut go = None;
        let mut open = None;
        let mut show = false;
        let mut copy = false;
        let target = doc.read(id, n.address, n.len).and_then(|bytes| byte_map::reference_target(doc, &n, &bytes));
        controls::action_group(ui, |row| {
            if !value.is_empty() {
                copy = row.action_off("Copy value", "bytes-copy-value", None);
            }
            show = row.action_off("Show in Tag data", "bytes-select-field", None);
            if let Some(t) = n.target
                && v.map.in_tag(t)
            {
                let what = if n.count == 1 { "element" } else { "elements" };
                let words = match n.field().map(|f| &f.kind) {
                    Some(tags::registry::Kind::Data) => format!("Go to the {} bytes", n.count),
                    _ => format!("Go to the {} {what}", n.count),
                };
                if row.action_off(&words, "bytes-follow-pair", None) {
                    go = Some(t);
                }
            }
            if let Some(target) = target {
                let name = doc.tag(target).map_or_else(String::new, |t| t.name.clone());
                if row.action_off(&format!("Open {name}"), "bytes-open-ref", None) {
                    open = Some(target);
                }
            }
        });
        if copy {
            set_clipboard(ui, &value);
        }
        if show {
            v.pick_node(i);
        }
        if let Some(t) = go {
            v.open.insert(i);
            v.go(v.map.offset(t));
        }
        if let Some(target) = open {
            actions.push(Action::Tag(TagAction::Select(target)));
        }
    }
    // The cursor read as every type.
    if theme::fold(ui, "Interpretations##bytes-readings", true) {
        readings(ui, doc, v, id, fonts, refusal, actions);
        let at = base + lo;
        let mut hex = false;
        let mut c = false;
        controls::action_group(ui, |row| {
            hex = row.action_off("Copy hex", "bytes-copy-hex", None);
            c = row.action_off("Copy as C", "bytes-copy-c", None);
        });
        if hex && let Some(b) = doc.read(id, at, hi - lo + 1) {
            set_clipboard(ui, &byte_map::hex_text(&b));
        }
        if c && let Some(b) = doc.read(id, at, hi - lo + 1) {
            let name = v.map.leaf_at(at).map_or_else(|| "bytes".into(), |i| byte_map::c_name(&v.map.nodes[i].path));
            set_clipboard(ui, &byte_map::c_array(&b, &name));
        }
    }
    bookmarks(ui, v, id, fonts);
    if v.diff {
        changes(ui, doc, v, id, fonts, refusal, actions);
    }
}

/// The cursor read as each [`Reading`], one key/value row each; a click on
/// a value opens it for typing, Enter writes it.
fn readings(
    ui: &Ui,
    doc: &TagDoc,
    v: &mut BytesView,
    id: TagId,
    fonts: &Fonts,
    refusal: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let (lo, hi) = v.selection();
    let at = v.map.base + lo;
    let room = (hi - lo + 1).max(8).min(v.map.size - lo);
    let bytes = doc.read(id, at, room.min(256)).unwrap_or_default();
    controls::readout(
        ui,
        &format!("At +{lo:#x}, {}", if v.big { "big-endian" } else { "little-endian" }),
        Some(theme::FAINT),
    );
    let mut commit = None;
    let mut cancel = false;
    for r in Reading::ALL {
        let _id = ui.push_id(r.label());
        let text = if r == Reading::Text {
            byte_map::read_as(r, &bytes[..(hi - lo + 1).min(bytes.len() as u32) as usize], v.big)
        } else {
            byte_map::read_in(doc, r, &bytes, v.big)
        };
        let editing = matches!(&v.edit, Some((er, _)) if *er == r);
        match v.edit.as_mut().filter(|_| editing) {
            Some((_, buf)) => {
                ui.align_text_to_frame_padding();
                ui.text_colored(theme::DIM, r.label());
                ui.same_line_with_pos(KV_KEY + ui.cursor_start_pos()[0]);
                ui.set_next_item_width(-1.0);
                let _code = ui.push_font(fonts.code);
                if ui.input_text("##bytes-edit", buf).enter_returns_true(true).build() {
                    commit = Some((r, buf.clone()));
                }
                if ui.is_key_pressed(Key::Escape) {
                    cancel = true;
                }
            }
            None => {
                let shown = text.clone().unwrap_or_else(|| "-".into());
                let tone = if text.is_some() { theme::TEXT } else { theme::FAINT };
                let tip = match refusal {
                    Some(why) => why.to_owned(),
                    None => format!("Click to write the bytes as {}", r.label()),
                };
                let hit = kv_row(ui, fonts, r.label(), r.label(), &shown, tone, Some(&tip));
                if hit.copy && text.is_some() {
                    set_clipboard(ui, &shown);
                }
                if hit.value && refusal.is_none() && text.is_some() {
                    let start = if r == Reading::Angle { shown.trim_end_matches('°').to_owned() } else { shown };
                    v.edit = Some((r, start));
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
}

/// The field's Disc, Saved and Draft readings, a key/value row each:
/// Saved in the accent where a package changes it (edited), Draft in amber
/// where it is unsaved. Each value whole, wrapped where long.
fn three_values(ui: &Ui, fonts: &Fonts, values: &byte_map::Values) {
    let none = "-";
    let disc = values.disc.as_deref().unwrap_or(none);
    let saved = values.saved.as_deref().unwrap_or(disc);
    let edited = saved != disc;
    let unsaved = values.draft != saved;
    let parts = [
        ("Disc", disc, theme::TEXT, "The map as shipped"),
        ("Saved", saved, if edited { theme::ACCENT } else { theme::TEXT }, "With the enabled packages"),
        ("Draft", values.draft.as_str(), if unsaved { theme::WARN } else { theme::TEXT }, "What the tab shows"),
    ];
    for (word, value, tone, tip) in parts {
        if kv_row(ui, fonts, word, word, value, tone, Some(tip)).copy {
            set_clipboard(ui, value);
        }
    }
}

/// The places marked this session, each going back on a click.
fn bookmarks(ui: &Ui, v: &mut BytesView, id: TagId, fonts: &Fonts) {
    let mine: Vec<(usize, Bookmark)> =
        v.bookmarks.iter().cloned().enumerate().filter(|(_, b)| b.tag == id).collect();
    if !theme::fold_count(ui, "Bookmarks##bytes-bookmarks", mine.len(), true) {
        return;
    }
    if mine.is_empty() {
        controls::note(ui, "The bookmark button in the toolbar marks the selection to come back to.", Some(theme::FAINT));
    }
    let mut go = None;
    let mut remove = None;
    for (k, b) in mine {
        let _id = ui.push_id(k);
        if let Some(hit) = list_row(ui, fonts, &format!("bytes-bookmark-{k}"), Some(icon::BOOKMARK), &b.label, &format!("+{:#x}", b.offset), Some((icon::CLOSE, "Remove the bookmark"))) {
            match hit {
                RowHit::Row => go = Some((b.offset, b.len)),
                RowHit::Trailing => remove = Some(k),
            }
        }
    }
    if let Some((o, len)) = go {
        v.select(o, len);
    }
    if let Some(k) = remove {
        v.bookmarks.remove(k);
    }
}

/// What a click on a [`list_row`] hit.
enum RowHit {
    Row,
    Trailing,
}

/// A row of the inspector's lists: an optional glyph, `label` cut to the
/// room, `meta` faint in the code font at the right, and an optional
/// trailing icon button (`glyph`, tooltip).
fn list_row(
    ui: &Ui,
    fonts: &Fonts,
    id: &str,
    glyph: Option<&str>,
    label: &str,
    meta: &str,
    trailing: Option<(&str, &str)>,
) -> Option<RowHit> {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(60.0);
    let tail = if trailing.is_some() { KV_COPY + 4.0 } else { 0.0 };
    let mut hit = None;
    ui.set_cursor_screen_pos([x, y]);
    if ui.selectable_config(format!("##{id}")).size([w - tail, KV_ROW]).build() {
        hit = Some(RowHit::Row);
    }
    let hovered = ui.is_item_hovered();
    let line = ui.text_line_height();
    let ty = y + ((KV_ROW - line) * 0.5).round();
    let mut tx = x + 2.0;
    let dl = ui.get_window_draw_list();
    if let Some(g) = glyph {
        let _icon = theme::icon_size(ui, 13.0);
        dl.add_text([tx, y + ((KV_ROW - ui.text_line_height()) * 0.5).round()], theme::DIM, g);
        tx += ui.calc_text_size(g)[0] + 6.0;
    }
    let meta_w = {
        let _code = ui.push_font(fonts.code);
        let mw = ui.calc_text_size(meta)[0];
        dl.add_text([x + w - tail - mw - 4.0, ty], theme::FAINT, meta);
        mw
    };
    let room = (x + w - tail - meta_w - 12.0 - tx).max(0.0);
    let shown = theme::fit(ui, label, room);
    dl.add_text([tx, ty], if hovered { theme::TEXT } else { theme::DIM }, &shown);
    drop(dl);
    if hovered && shown != label {
        ui.set_item_tooltip(label);
    }
    if let Some((g, tip)) = trailing {
        ui.set_cursor_screen_pos([x + w - KV_COPY, y + ((KV_ROW - KV_COPY) * 0.5).round()]);
        if theme::icon_button_sized(ui, g, &format!("{id}-trail"), tip, false, KV_COPY) {
            hit = Some(RowHit::Trailing);
        }
    }
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, KV_ROW]);
    hit
}

/// The bytes changed from the loaded file, each run with **Revert**.
fn changes(
    ui: &Ui,
    doc: &TagDoc,
    v: &mut BytesView,
    id: TagId,
    fonts: &Fonts,
    refusal: Option<&str>,
    actions: &mut Vec<Action>,
) {
    v.refresh_changes(doc, id);
    if !theme::fold_count(ui, "Changes from the file##bytes-changes", v.changes.len(), true) {
        return;
    }
    if v.changes.is_empty() {
        controls::note(ui, "No byte differs from the loaded file.", Some(theme::FAINT));
        return;
    }
    let mut go = None;
    let mut revert = None;
    let revert_button = refusal.is_none().then_some((icon::UNDO, "Revert: write the file's bytes back"));
    for (k, &(o, n)) in v.changes.iter().take(CHANGES_SHOWN).enumerate() {
        let _id = ui.push_id(k);
        let name = v.map.leaf_at(v.map.base + o).map_or_else(|| format!("+{o:#x}"), |i| v.map.nodes[i].path.clone());
        match list_row(ui, fonts, &format!("bytes-change-row-{k}"), None, &name, &format!("+{o:#x} \u{b7} {n}"), revert_button) {
            Some(RowHit::Row) => go = Some((o, n)),
            Some(RowHit::Trailing) => revert = Some((o, n)),
            None => {}
        }
    }
    if v.changes.len() > CHANGES_SHOWN {
        controls::note(ui, &format!("and {} more", v.changes.len() - CHANGES_SHOWN), Some(theme::FAINT));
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
        let dir = std::env::temp_dir().join(format!("h2studio-{name}-{}", std::process::id()));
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
        // Eight offset digits and two of gap: the cells start at 100.
        let g = Geom { cw, digits: 8, cols: 16 };
        assert_eq!(byte_under([100.0, 0.0], o, g), Some(0));
        assert_eq!(byte_under([130.0, 0.0], o, g), Some(1));
        // The ninth cell sits after the gap.
        assert_eq!(byte_under([g.cell(8) + 5.0, 0.0], o, g), Some(8));
        assert_eq!(byte_under([g.cell(15) + 5.0, 0.0], o, g), Some(15));
        let ascii0 = 10.0 * cw + 3.0 * 16.0 * cw + cw + 2.0 * cw;
        assert_eq!(g.ascii0(), ascii0);
        assert_eq!(byte_under([ascii0 + 35.0, 0.0], o, g), Some(3));
        assert_eq!(byte_under([5.0, 0.0], o, g), None, "the offset column");
        // Eight a row: no gap, the text column right after the cells.
        let g8 = Geom { cw, digits: 4, cols: 8 };
        assert_eq!(g8.hex0(), 60.0);
        assert_eq!(byte_under([g8.cell(7) + 5.0, 0.0], o, g8), Some(7));
        assert_eq!(byte_under([g8.ascii0() + 75.0, 0.0], o, g8), Some(7));
        assert_eq!(g8.width(), g8.ascii0() + 80.0);
    }

    #[test]
    fn the_bytes_offset_column_is_as_wide_as_the_tag() {
        assert_eq!(offset_digits(20), 4);
        assert_eq!(offset_digits(0x1_0000), 4);
        assert_eq!(offset_digits(0x1_0001), 6);
        assert_eq!(offset_digits(0x100_0001), 8);
    }

    /// Three panes where they fit, the grid at its own width; one side
    /// pane, then eight bytes a row, then the grid over the side pane.
    #[test]
    fn the_bytes_panes_fit_the_width() {
        let (n16, n8) = (600.0, 330.0);
        let (p, cols) = fit_panes(1400.0, n16, n8, 0.0);
        assert_eq!(cols, 16);
        let Panes::Three { tree, grid, side } = p else { panic!("{p:?}") };
        assert_eq!(grid, n16);
        assert!((TREE_MIN..=TREE_MAX).contains(&tree) && (SIDE_MIN..=SIDE_MAX).contains(&side), "{p:?}");
        assert!((tree + grid + side + 2.0 * SPLIT - 1400.0).abs() < 0.01, "{p:?}");
        // A dragged tree keeps its width; the grid's pane takes the rest.
        let (p, _) = fit_panes(1400.0, n16, n8, 200.0);
        let Panes::Three { tree, grid, side } = p else { panic!("{p:?}") };
        assert_eq!((tree, side), (200.0, SIDE_MAX));
        assert!(grid > n16);
        assert!(matches!(fit_panes(900.0, n16, n8, 0.0), (Panes::Two { .. }, 16)));
        assert!(matches!(fit_panes(700.0, n16, n8, 0.0), (Panes::Two { .. }, 8)));
        assert_eq!(fit_panes(560.0, n16, n8, 0.0), (Panes::Stacked, 8));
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
        // And the other way: a Tag data pick moves the cursor.
        panel.selected = Some(Selected { address: crate::app::tag_tests::WEAP + 6, prefix: String::new(), ..s.clone() });
        v.sync(doc, id, &mut panel);
        assert_eq!(v.selection(), (6, 7));
        assert_eq!(v.node, v.map.by_path("mode"));
    }

    /// One selection: a Tag data row selects its bytes, a path picked here
    /// (by its FieldAddr path) selects the Tag data row, and back.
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
        // A Tag data pick of another row moves the range and the address.
        panel.selected = Some(Selected { address: crate::app::tag_tests::WEAP + 6, path: "mode".into(), prefix: String::new(), ..s });
        v.sync(doc, id, &mut panel);
        assert_eq!(v.selected_addr(doc).unwrap().path.as_str(), "mode");
        assert!(!v.select_path(&FieldPath::new("nothing")));
    }

    /// `path#data` selects a data reference's bytes, and the Descriptor /
    /// Data pair moves between them and the descriptor.
    #[test]
    fn hash_data_selects_the_payload() {
        let dir = std::env::temp_dir().join(format!("h2studio-bytes-view-data-{}", std::process::id()));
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
        // Tag data selects the data field itself.
        v.sync(doc, id, &mut panel);
        assert_eq!(panel.selected.as_ref().map(|s| s.path.as_str()), Some("blob"));
        assert!(v.select_path(&FieldPath::new("blob")));
        assert_eq!(v.map.data_pair(v.current().unwrap()), Some(data));
        assert_eq!(v.selection(), (0x30, 0x37), "the descriptor");
    }
}
