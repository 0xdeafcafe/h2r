//! A tag's bytes (docs/apps/studio/bytes-lens.md): its fields at the left
//! ([`tree`]), the bytes in the middle and, in the Bytes pane, what the ones
//! picked mean ([`meaning`]). A pick in any of them, or in the form, is the
//! same field in all. What is typed goes through the tag editor's own write
//! (`app::byte_map::write`), so Undo takes it back. The map of the fields,
//! what the bytes read as and what a search finds are `app::byte_map`'s,
//! which `tag.bytes` answers from too.

mod find;
pub(super) mod meaning;
mod tree;

use std::cell::Cell;
use std::collections::HashSet;

use dear_imgui_rs::{PopupQueryFlags, Ui};
use map::TagId;
use ::tags::registry::Kind;

use super::{View, form, show};
use crate::app::byte_map::{self, ByteMap, NodeKind, Tone};
use crate::app::byte_place::{self, Beside};
use crate::app::field_addr::FieldPath;
use crate::app::frame::plural;
use crate::app::shell::LinkPage;
use crate::app::tag_doc::{Access, TagDoc, TagEntry};
use crate::app::{Action, App, TagAction, tag_api};
use crate::fields::{Element, PanelState, Selected};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::feedback;
use crate::ui::kit::hex::{self, Caret, HexGrid, HexHit, Look};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pane::{self, Splitter};
use crate::ui::kit::row::Rows;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::{self, Cx};
use crate::ui::tags::{self, go_to_tag, keys, receipt};

/// A map with at most this many nodes is made again on every edit; a bigger
/// one when the tag's shape changes.
const SMALL_MAP: usize = 4096;
/// How wide the fields start, and the least a drag leaves them.
const TREE_W: f32 = size::FIELD_TREE;
const TREE_LEAST: f32 = size::LIST_SIDE_MIN;
/// Digits typed one after another are one step of Undo.
const TYPED: u64 = 0xb17e_0000_0000_0000;
const POINTER: &str = "A pointer or a count can be read, not typed over";
const HINT: &str = "Type to overwrite. Tab goes to the next field, Shift with the arrows selects.";

/// The bytes of the tag in front, and what is picked of them.
#[derive(Default)]
pub(super) struct Bytes {
    map: ByteMap,
    /// What the map was made for: the tag, its shape and its edits.
    built: Option<(TagId, u64, u64)>,
    caret: Caret,
    /// Counts the picks: digits typed after one pick are one step.
    run: u64,
    /// The field picked, and the open ones.
    node: Option<usize>,
    open: HashSet<usize>,
    tree_shut: bool,
    /// Bring the field picked into sight.
    to_node: bool,
    /// The form's selected row last followed, or set from here.
    synced: Option<(TagId, u32)>,
    /// A field to select in the form.
    to_fields: Option<usize>,
    /// The tag beside the saved one, and what that was made of.
    saved: Beside,
    saved_for: Option<(TagId, u64)>,
    /// The kinds of field the tag has.
    tones: Vec<Tone>,
    find: find::Find,
    side: meaning::Side,
    /// Why what was asked for was not done.
    note: Option<String>,
    /// The fields' width as a drag left it.
    tree_w: Option<f32>,
}

/// A command of the grid's menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Copy,
    CopyC,
    Paste,
    PutBack,
    Follow,
}

/// The colour of a kind of field, and its name.
fn colour(tone: Tone) -> ([f32; 4], &'static str) {
    match tone {
        Tone::Number => (theme::BYTES_NUMBER, "Number"),
        Tone::Choice => (theme::BYTES_CHOICE, "Choice or flags"),
        Tone::Text => (theme::BYTES_TEXT, "Name"),
        Tone::Reference => (theme::BYTES_REFERENCE, "Tag"),
        Tone::Pointer => (theme::BYTES_POINTER, "List"),
        Tone::Payload => (theme::BYTES_PAYLOAD, "Data"),
        Tone::Pad => (theme::BYTES_PAD, "Padding"),
        Tone::Unknown => (theme::BYTES_UNKNOWN, "Not known"),
    }
}

/// The kinds of field `map` has, in the order they are named.
fn tones_of(map: &ByteMap) -> Vec<Tone> {
    let leaf = |(i, n): (usize, &byte_map::Node)| (n.kind != NodeKind::Element && !n.has_children(i)).then(|| n.tone());
    let has: HashSet<&'static str> = map.nodes.iter().enumerate().filter_map(leaf).map(Tone::id).collect();
    [Tone::Number, Tone::Choice, Tone::Text, Tone::Reference, Tone::Pointer, Tone::Pad, Tone::Payload, Tone::Unknown]
        .into_iter().filter(|tone| has.contains(tone.id())).collect()
}

/// The run of `runs`, `(offset, length)` by offset, that has `at`.
fn within(runs: &[(u32, u32)], at: u32) -> bool {
    let n = runs.partition_point(|&(from, _)| from <= at);
    n > 0 && at - runs[n - 1].0 < runs[n - 1].1
}

/// How wide the fields are beside a grid that needs `needs` at 16 and at 8
/// to a row, of `w`, and how many to a row. No width: they do not fit.
fn share(w: f32, needs: [f32; 2], asked: f32) -> (Option<f32>, u32) {
    for (need, cols) in needs.into_iter().zip([16, 8]) {
        let room = tree_room(w, need);
        if room >= TREE_LEAST {
            return (Some(asked.min(room).max(TREE_LEAST)), cols);
        }
    }
    (None, if w >= needs[0] { 16 } else { 8 })
}

fn tree_room(width: f32, grid_need: f32) -> f32 {
    width - grid_need - size::PANE_GAP
}

impl Bytes {
    fn rebuild(&mut self, doc: &TagDoc, id: TagId) {
        let now = (id, doc.shape_rev(), doc.rev());
        let big = self.map.nodes.len() > SMALL_MAP;
        if self.built.is_some_and(|was| was == now || (big && (was.0, was.1) == (now.0, now.1))) {
            return;
        }
        let same = self.built.is_some_and(|was| was.0 == id);
        self.map = ByteMap::build(doc, id);
        self.built = Some(now);
        self.tones = tones_of(&self.map);
        if same {
            self.caret.fit(self.map.size);
            self.node = self.node.filter(|n| *n < self.map.nodes.len());
            return;
        }
        *self = Bytes {
            map: std::mem::take(&mut self.map),
            built: self.built,
            tones: std::mem::take(&mut self.tones),
            find: std::mem::take(&mut self.find),
            side: std::mem::take(&mut self.side).of_another(),
            tree_w: self.tree_w,
            ..Bytes::default()
        };
        if let Some(n) = self.map.leaf_at(self.map.base).map(|i| &self.map.nodes[i]) {
            self.caret.about(0, n.len.min(self.map.size));
        }
    }

    /// Go to the field at `address`, which a link or an agent asked for.
    pub(super) fn go(&mut self, doc: &TagDoc, id: TagId, address: u32) {
        self.rebuild(doc, id);
        if let Some(i) = self.map.leaf_at(address) {
            self.pick_node(i);
            self.to_node = true;
        }
    }

    /// Follow the form's selected row, and hand it the field picked here.
    pub(super) fn sync(&mut self, doc: &TagDoc, id: TagId, panel: &mut PanelState) {
        self.rebuild(doc, id);
        if self.saved_for != Some((id, doc.rev())) {
            self.saved = byte_place::saved(doc, &self.map);
            self.saved_for = Some((id, doc.rev()));
        }
        if let Some(i) = self.to_fields.take() {
            self.synced = select_in_fields(&self.map, doc, id, i, panel).or(self.synced);
            return;
        }
        let asked = panel.open_bytes.take();
        let selected = panel.selected.as_ref().filter(|s| s.tag == id);
        // **Show in Bytes** on an entry of a list: the whole of it.
        if asked
            && let Some(e) = panel.bytes.as_ref().filter(|e| e.tag == id && self.map.in_tag(e.at))
            && selected.is_none_or(|s| s.at != e.at)
        {
            let entry = |n: &byte_map::Node| n.kind == NodeKind::Element && n.address == e.at;
            if let Some(i) = self.map.nodes.iter().position(entry) {
                self.open.insert(i);
                self.reveal(i);
            }
            self.pick(self.map.offset(e.at), e.layout.size);
            return;
        }
        let Some(s) = selected else { return };
        if (!asked && self.synced == Some((id, s.address))) || !self.map.in_tag(s.address) {
            return;
        }
        self.synced = Some((id, s.address));
        let Some(mut i) = self.map.leaf_at(s.address) else { return };
        // Data is shown by its own bytes, not by where they are.
        if asked && let Some(data) = self.map.data_pair(i).filter(|d| self.map.in_tag(self.map.nodes[*d].address)) {
            i = data;
        }
        self.reveal(i);
        self.pick(self.map.offset(self.map.nodes[i].address), self.map.nodes[i].len);
    }

    /// Pick `len` bytes from `offset`.
    fn pick(&mut self, offset: u32, len: u32) {
        self.caret.pick(offset, len);
        self.caret.fit(self.map.size);
        self.run += 1;
        self.note = None;
    }

    /// Open the fields down to `i` and make it the one picked.
    fn reveal(&mut self, i: usize) {
        self.tree_shut = false;
        self.open.extend(self.map.ancestors(i).into_iter().filter(|a| *a != i));
        self.node = Some(i);
        self.to_node = true;
    }

    /// Pick field `i`, here and in the form.
    fn pick_node(&mut self, i: usize) {
        self.reveal(i);
        self.to_node = false;
        self.to_fields = Some(i);
        let (address, len) = (self.map.nodes[i].address, self.map.nodes[i].len);
        if self.map.in_tag(address) {
            self.pick(self.map.offset(address), len);
        }
    }

    /// Pick `len` bytes from `offset`, and the field they start in.
    fn pick_run(&mut self, offset: u32, len: u32) {
        self.pick(offset, len);
        self.track();
    }

    /// Go to the field at `offset`: the whole of it when it starts there.
    fn pick_at(&mut self, offset: u32) {
        let at = self.map.base + offset;
        let len = self.map.leaf_at(at).map(|i| &self.map.nodes[i]).filter(|n| n.address == at).map_or(1, |n| n.len);
        self.pick_run(offset, len);
    }

    /// Go to what `path` names: a field, an entry, or the bytes of its data
    /// (`path#data`). Whether the tag has it.
    fn select_path(&mut self, path: &FieldPath) -> bool {
        let found = self.map.by_field_path(path).filter(|i| self.map.in_tag(self.map.nodes[*i].address));
        if let Some(i) = found {
            self.pick_node(i);
            self.to_node = true;
        }
        found.is_some()
    }

    /// The field picked: the fields' own pick, or the one the caret is in.
    fn current(&self) -> Option<usize> {
        self.node.or_else(|| self.map.leaf_at(self.map.base + self.caret.at()))
    }

    /// The field the caret is in is the one picked.
    fn track(&mut self) {
        let leaf = self.map.leaf_at(self.map.base + self.caret.at());
        if let Some(i) = leaf.filter(|i| self.node != Some(*i)) {
            self.reveal(i);
            self.to_fields = Some(i);
        }
    }

    /// The caret went to a byte: its whole field is picked, but for data,
    /// which can be long.
    fn moved(&mut self, grew: bool) {
        let leaf = self.map.leaf_at(self.map.base + self.caret.at()).map(|i| &self.map.nodes[i]);
        if let Some(n) = leaf.filter(|n| !grew && n.kind == NodeKind::Field) {
            self.caret.about(self.map.offset(n.address), n.len);
        }
        self.track();
    }

    /// The field after the bytes picked. Padding is passed over.
    fn after(&self) -> Option<usize> {
        let from = self.map.base + self.caret.span().1 + 1;
        let rest = (self.map.base + self.map.size).checked_sub(from)?;
        self.map.leaves_in(from, rest).find(|i| self.map.nodes[*i].address >= from && self.map.nodes[*i].tone() != Tone::Pad)
    }

    /// The fields before them.
    fn before(&self) -> impl Iterator<Item = usize> + '_ {
        let leaves = self.map.leaves_in(self.map.base, self.caret.span().0);
        leaves.filter(|i| self.map.nodes[*i].tone() != Tone::Pad)
    }

    /// Why `len` bytes from `at` cannot be typed over, if they cannot.
    fn refusal(&self, doc: &TagDoc, id: TagId, at: u32, len: u32) -> Option<&'static str> {
        let pointer = || self.map.leaves_in(self.map.base + at, len).any(|i| self.map.nodes[i].tone() == Tone::Pointer);
        byte_map::refusal(doc, id).or_else(|| pointer().then_some(POINTER))
    }

    /// Write `bytes` from `at`, as one step of Undo.
    fn write(&mut self, doc: &TagDoc, id: TagId, at: u32, mut bytes: Vec<u8>, actions: &mut Vec<Action>) {
        bytes.truncate(self.map.size.saturating_sub(at) as usize);
        if bytes.is_empty() {
            return;
        }
        self.note = self.refusal(doc, id, at, bytes.len() as u32).map(str::to_owned);
        if self.note.is_none() {
            let address = self.map.base + at;
            actions.push(Action::Tag(byte_map::write(id, address, bytes, byte_map::write_label(&self.map, address), None)));
            actions.push(Action::Tag(TagAction::Seal));
        }
    }

    /// Type `digits` over the bytes from the caret.
    fn type_over(&mut self, doc: &TagDoc, id: TagId, digits: &[u8], actions: &mut Vec<Action>) {
        // A byte's first digit is not in the tag yet when its second comes
        // in the same frame.
        let mut held: Option<(u32, u8)> = None;
        for d in digits {
            let at = self.caret.at();
            self.note = self.refusal(doc, id, at, 1).map(str::to_owned);
            if self.note.is_some() {
                return;
            }
            let address = self.map.base + at;
            let now = held.filter(|(of, _)| *of == at).map(|(_, b)| b);
            let Some(now) = now.or_else(|| doc.read(id, address, 1)?.first().copied()) else { return };
            let new = byte_map::type_nibble(now, !self.caret.low(), *d);
            held = Some((at, new));
            let label = byte_map::write_label(&self.map, address);
            actions.push(Action::Tag(byte_map::write(id, address, vec![new], label, Some(TYPED | self.run))));
            if self.caret.typed(self.map.size) {
                self.moved(false);
            }
        }
    }

    /// Put the saved tag's bytes back over the ones picked.
    fn put_back(&mut self, doc: &TagDoc, id: TagId, actions: &mut Vec<Action>) {
        let at = self.caret.span().0;
        match self.saved.read(at, self.caret.len()) {
            Some(saved) => self.write(doc, id, at, saved, actions),
            None => self.note = Some("The saved tag has no such entry".to_owned()),
        }
    }

    /// The tag the field picked names.
    fn names(&self, doc: &TagDoc, id: TagId) -> Option<TagId> {
        let n = &self.map.nodes[self.current()?];
        byte_map::reference_target(doc, n, &doc.read(id, n.address, n.len)?)
    }

    /// Whether the field picked has entries or data in the tag, and where.
    fn holds(&self) -> Option<u32> {
        let n = &self.map.nodes[self.current()?];
        n.target.filter(|to| n.count > 0 && self.map.in_tag(*to))
    }

    /// Go to a list's entries or to data, or open the tag that is named.
    fn follow(&mut self, app: &App, id: TagId, actions: &mut Vec<Action>) {
        if let Some(to) = self.holds() {
            self.open.extend(self.current());
            self.pick_at(self.map.offset(to));
        } else if let Some(tag) = self.names(app.shown_tags(), id) {
            go_to_tag(app, tag, actions);
        }
    }

    /// Whether a byte picked is not as it was saved.
    fn changed(&self) -> bool {
        let (lo, hi) = self.caret.span();
        self.saved.differs.iter().any(|&(from, len)| from <= hi && lo < from + len)
    }

    /// The hint of the status bar: what went wrong, what the search found,
    /// or what the keys do.
    pub(super) fn hint(&self) -> String {
        self.note.clone().or_else(|| self.find.said.clone()).unwrap_or_else(|| HINT.to_owned())
    }

    /// The cells of the status bar.
    pub(super) fn cells(&self) -> Vec<shell::Cell> {
        if self.map.size == 0 {
            return Vec::new();
        }
        let (lo, hi) = self.caret.span();
        let place = if lo == hi { at(lo) } else { format!("{} to {}", at(lo), at(hi)) };
        let still = |id, words, does| shell::Cell { id, words, does, acts: false };
        let mut cells = vec![
            still("bytes-at", place, "Where the bytes picked are, from the tag's first"),
            still("bytes-len", format!("{} of {} bytes", self.caret.len(), self.map.size), "How many are picked"),
        ];
        if !self.saved.differs.is_empty() {
            let words = plural(self.saved.differs.len(), "change", "changes");
            cells.push(shell::Cell { id: "bytes-changes", words, does: "Shows what differs from the saved tag", acts: true });
        }
        cells
    }

    /// The bytes and the fields beside them, over the whole document.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, t: &TagEntry) {
        let ui = cx.ui;
        self.keys(cx.app, ui);
        if let Access::None(why) = &t.access {
            return form::elsewhere(cx, t, why);
        }
        if self.map.size == 0 {
            feedback::empty(ui, "tag-bytes-none", Icon::Bytes, "This tag has no bytes here", "Open a level that has it", None, cx.room);
            return;
        }
        let (app, st, actions) = (&mut *cx.app, &mut cx.studio.tags, &mut *cx.actions);
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top_column(|column| {
            column.put(|_| {
                tags::access_band(ui, app, t);
                receipt::bands(ui, app, st, t, actions);
            });
        });
        dock.fill(|area| self.document(ui, app, t, area, actions));
        app.tag_views.live.selected = st.selected(app);
    }

    fn document(&mut self, ui: &Ui, app: &App, tag: &TagEntry, area: Area, actions: &mut Vec<Action>) {
        // Hex already leaves one edge before the offsets and two after the text.
        let grid_pad = Pad { left: space::edge(), ..Pad::sides(0.0, space::GROUP) };
        let needs = [16, 8].map(|cols| hex::width(ui, self.map.size, cols) + grid_pad.left + grid_pad.right);
        let (fields, cols) = share(area.width(), needs, self.tree_w.unwrap_or(TREE_W));
        let mut dock = Dock::new(ui, area);
        if let Some(mut width) = fields {
            dock.left(Len::Is(width), |field_area| {
                self.fields(ui, app, tag, field_area, actions);
            });
            let most = tree_room(area.width(), needs[usize::from(cols == 8)]);
            dock.left(Len::Is(size::PANE_GAP), |rail| {
                let splitter = Splitter { id: "tag-bytes-width", upright: true, length: rail.height(), after: false, usual: &[TREE_W], ends: [TREE_LEAST, most] };
                if splitter.show(ui, &mut width) {
                    self.tree_w = Some(width);
                }
            });
        }
        dock.fill(|grid| {
            grid.pad(grid_pad).draw(ui, |body| self.grid(ui, app, tag.id, cols, body.size(), actions));
        });
    }

    fn fields(&mut self, ui: &Ui, app: &App, tag: &TagEntry, area: Area, actions: &mut Vec<Action>) {
        area.paint(t::PANE).pad(Pad { top: space::GROUP, ..Pad::default() }).draw(ui, |body| {
            pane::window::fixed(ui, "##tag-bytes-tree", body.size(), || {
                Rows::default().rooted().within(ui, || tree::draw(ui, app, self, tag, actions));
            });
        });
    }

    /// The keys of the whole page.
    fn keys(&mut self, app: &mut App, ui: &Ui) {
        let Some(key) = keys::pressed(ui) else { return };
        match key {
            "find_next" => self.step(true),
            "find_previous" => self.step(false),
            _ if ui.io().want_text_input() || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) => {}
            "bytes" => show(app, View::Form.id()),
            "help" => app.open_tool_page(LinkPage::Shortcuts),
            _ => {}
        }
    }

    fn grid(&mut self, ui: &Ui, app: &App, id: TagId, cols: u32, room: [f32; 2], actions: &mut Vec<Action>) {
        let doc = app.shown_tags();
        let mut caret = self.caret;
        let asked = Cell::new(None);
        let hit = {
            let map = &self.map;
            let tone = |at: u32| map.leaf_at(map.base + at).map_or(Tone::Unknown, |i| map.nodes[i].tone());
            let look = |at: u32, b: u8| Look {
                ink: if b == 0 { t::DISABLED } else { colour(tone(at)).0 },
                changed: within(&self.saved.differs, at),
                found: self.find.has(at),
            };
            let read = |from: u32, len: u32| doc.read(id, map.base + from, len).unwrap_or_default();
            let names = |at: Option<u32>| self.said(doc, id, at);
            let fields = [self.after().is_some(), self.before().next().is_some()];
            let grid = HexGrid { id: "tag-bytes", bytes: map.size, cols, read: &read, look: &look, names: &names, fields };
            grid.show(ui, &mut caret, room, || asked.set(self.menu(ui, doc, id)))
        };
        self.caret = caret;
        match hit {
            Some(HexHit::Moved { grew }) => {
                self.run += 1;
                self.note = None;
                self.moved(grew);
            }
            Some(HexHit::Digits(digits)) => self.type_over(doc, id, &digits, actions),
            Some(HexHit::Field { back }) => {
                let to = if back { self.before().last() } else { self.after() };
                if let Some(i) = to {
                    self.pick_node(i);
                    self.to_node = true;
                }
            }
            Some(HexHit::Opened) => asked.set(Some(Ask::Follow)),
            Some(HexHit::Copy) => asked.set(Some(Ask::Copy)),
            Some(HexHit::Paste) => asked.set(Some(Ask::Paste)),
            None => {}
        }
        let at = self.caret.span().0;
        let picked = || doc.read(id, self.map.base + at, self.caret.len());
        match asked.get() {
            Some(Ask::Copy) => interact::set_system_text(ui, &picked().map(|b| byte_map::hex_text(&b)).unwrap_or_default()),
            Some(Ask::CopyC) => {
                let name = self.current().map_or_else(|| "bytes".to_owned(), |i| byte_map::c_name(&self.map.nodes[i].path));
                interact::set_system_text(ui, &picked().map(|b| byte_map::c_array(&b, &name)).unwrap_or_default());
            }
            Some(Ask::Paste) => match interact::system_text(ui).ok_or("Nothing is copied".to_owned()).and_then(|words| byte_map::parse_hex(&words)) {
                Ok(bytes) => self.write(doc, id, at, bytes, actions),
                Err(why) => self.note = Some(format!("Only bytes such as 00 80 3F can be pasted: {why}")),
            },
            Some(Ask::PutBack) => self.put_back(doc, id, actions),
            Some(Ask::Follow) => self.follow(app, id, actions),
            None => {}
        }
    }

    /// The name of the field that has `byte`, and what is said of it.
    fn said(&self, doc: &TagDoc, id: TagId, byte: Option<u32>) -> (String, String) {
        let Some(offset) = byte else {
            return ("Bytes".to_owned(), "Click a byte to pick its field, and type over it".to_owned());
        };
        match self.map.leaf_at(self.map.base + offset) {
            Some(i) => {
                let n = &self.map.nodes[i];
                let what = format!("{} at {}, {}", colour(n.tone()).1, at(self.map.offset(n.address)), plural(n.len as usize, "byte", "bytes"));
                (self.map.words(doc, id, i), what)
            }
            None => (at(offset), "No field has this byte".to_owned()),
        }
    }

    /// The rows of the grid's right-click menu, and the one picked.
    fn menu(&self, ui: &Ui, doc: &TagDoc, id: TagId) -> Option<Ask> {
        let (at, len) = (self.caret.span().0, self.caret.len());
        let why = self.refusal(doc, id, at, len);
        let mut asked = None;
        let mut row = |ask: Ask, row: MenuRow<'_>| {
            if row.show(ui) {
                asked = Some(ask);
            }
        };
        row(Ask::Copy, MenuRow::new("tag-bytes-copy", "Copy").does("Copies the bytes picked as hex").icon(Icon::Copy).key(keys::bound("copy")));
        row(Ask::CopyC, MenuRow::new("tag-bytes-copy-c", "Copy as C").does("Copies them as an array for a C program"));
        row(Ask::Paste, MenuRow::new("tag-bytes-paste", "Paste").does("Writes the hex you copied over them").icon(Icon::Paste).key(keys::bound("paste")).off(why));
        menu::rule(ui);
        let same = (!self.changed()).then_some("They are as they were saved");
        row(Ask::PutBack, MenuRow::new("tag-bytes-back", "Put back").does("Writes the saved bytes over them").icon(Icon::Undo).off(why.or(same)));
        let (words, does) = match self.current().map(|i| self.map.nodes[i].field().map(|f| &f.kind)) {
            Some(Some(Kind::Block(_))) => ("Go to its entries", "Goes to where the list's entries start"),
            Some(Some(Kind::Data)) => ("Go to its data", "Goes to where the data starts"),
            _ => ("Open the tag", "Opens the tag it names"),
        };
        let nothing = (self.holds().is_none() && self.names(doc, id).is_none()).then_some("It names no tag and holds no entries");
        row(Ask::Follow, MenuRow::new("tag-bytes-follow", words).does(does).icon(Icon::Forward).key(Bound::Own("Return")).off(nothing));
        asked
    }
}

/// How far in, as the page writes it.
fn at(offset: u32) -> String {
    format!("0x{offset:02X}")
}

/// Make field `i` the form's selected row, with its lists open there. The
/// row it selected.
fn select_in_fields(map: &ByteMap, doc: &TagDoc, id: TagId, i: usize, panel: &mut PanelState) -> Option<(TagId, u32)> {
    let k = match map.nodes.get(i)?.kind {
        NodeKind::Field => i,
        // Data is its field's.
        NodeKind::Payload => map.by_path(&map.nodes[i].path)?,
        // An entry is its first field.
        NodeKind::Element if map.nodes[i].has_children(i) => i + 1,
        NodeKind::Element => return None,
    };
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
        interact::pick_field(id, &n.path, matches!(f.kind, Kind::Block(_)));
    }
    panel.bytes = Some(Element { tag: id, at: n.element, layout });
    if let Ok(focus) = tag_api::field_focus(doc, id, &n.path) {
        panel.focus_field(id, focus);
    }
    Some((id, n.address))
}

#[cfg(test)]
mod tests;
