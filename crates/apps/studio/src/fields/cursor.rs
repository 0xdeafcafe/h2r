//! The form owns the cursor. The order is rebuilt by the same walk that
//! draws the form, including section heads, the lines that fold what is
//! under them, and the shown element of a list.
//!
//! A row can have several parts ([`Cx::parts`]): the numbers of a run, then
//! its buttons. Left and Right go along them, Return edits or presses the
//! one with the ring, and Tab goes from one number to the next before it
//! goes to the next row.
use super::{Cx, Row, keys, picker};
use crate::theme;
use crate::ui::kit::layout::Area;
use dear_imgui_rs::Ui;
use map::TagId;
use tags::registry::{Kind, Layout};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Section(u32, String),
    Field(u32),
    Element(u32),
    /// The line that shows or hides an element's empty lists.
    Empties(u32),
    /// The line over the fields nothing names.
    Unnamed(u32),
}

/// The keys that act on the cursor's row. One of them brings its outline;
/// the shell's chords (Save, Undo, Find) leave the outline as it is.
const ROW_KEYS: &[&str] = &[
    "up", "down", "left", "right", "next", "previous", "section_up", "section_down", "escape", "edit",
    "menu", "play", "flags_return", "flags_escape", "revert", "revert_disc", "add", "remove", "duplicate", "move_up", "move_down",
    "list_tab", "list_open", "list_table", "list_sort", "list_clear", "list_copy", "list_paste", "list_over", "list_alone", "list_bytes",
];

#[derive(Clone, Default, Debug)]
pub(super) struct Cursor {
    tag: Option<TagId>,
    order: Vec<Place>,
    pub here: Option<Place>,
    pub editing: bool,
    pub key: Option<&'static str>,
    pub moved: bool,
    /// The part of the row the keys are on, 0 the first.
    pub part: usize,
    /// How many parts of the row are typed in, and how many it has, as it
    /// was last drawn.
    parts: (usize, usize),
    /// A number of the row's run is being typed in.
    pub typing: bool,
    /// The row names a tag the keys can open.
    opens: bool,
    /// Column offset to focus after moving vertically in a table.
    pub column: Option<u32>,
    /// The keys put the cursor on its row, so its 1 pt outline is drawn.
    /// Any click takes the outline off; the row stays the cursor's, and the
    /// next key moves on from it.
    pub by_keys: bool,
    /// A row is current, by the keys or by a click: the help line
    /// describes it. Until one is, the line holds the row keys.
    pub marked: bool,
    /// The pointer put the row's control in edit (a number box enters
    /// typing on its release): the edit lasts as long as the control is
    /// active. An edit a key started lasts until a key or a click ends it.
    pub by_pointer: bool,
    /// Before and after a live keyboard step, so Escape can put the
    /// value back without overwriting an edit made elsewhere.
    stepped: Option<(u32, Vec<u8>, Vec<u8>)>,
    release: Option<u32>,
    /// Tab on a folded list must visit a field absent from last frame.
    first_in_list: bool,
}

impl Cursor {
    pub fn begin(&mut self, tag: TagId, key: Option<&'static str>) {
        if self.tag != Some(tag) {
            *self = Self { tag: Some(tag), ..Self::default() };
        }
        self.moved = false;
        self.first_in_list = false;
        if !self.editing {
            self.stepped = None;
            self.column = None;
        }
        // The page opens with no cursor row, and a click leaves the cursor's
        // row without its outline: the first key that acts on a row brings it.
        if key.is_some_and(|k| ROW_KEYS.contains(&k)) {
            self.by_keys = true;
        }
        self.key = key;
        match key {
            Some("escape" | "edit") if self.editing => {
                self.key = (key == Some("escape")).then_some("cancel");
                self.editing = false;
            }
            Some("escape") => {
                self.here = None;
                self.by_keys = false;
                self.marked = false;
                crate::ui::interact::clear_rows();
            }
            Some(k @ ("next" | "previous")) if self.editing && self.typed_beside(k == "previous").is_some() => {
                self.part = self.typed_beside(k == "previous").unwrap_or_default();
                self.editing = false;
                self.key = Some("tab_edit");
            }
            Some(k @ ("left" | "right")) if !self.editing && self.parts.1 > 1 && matches!(self.here, Some(Place::Field(_))) => {
                self.part = if k == "left" { self.part.saturating_sub(1) } else { (self.part + 1).min(self.parts.1 - 1) };
                self.key = None;
            }
            Some(k @ ("next" | "previous" | "up" | "down" | "section_up" | "section_down"))
                if !self.editing || matches!(k, "next" | "previous") =>
            {
                let back = matches!(k, "previous" | "up" | "section_up");
                let sections = k.starts_with("section");
                let tab = matches!(k, "previous" | "next");
                self.editing = false;
                let from = self.order.iter().position(|p| Some(p) == self.here.as_ref());
                let mut candidates = self.order.iter().enumerate().filter(|(i, p)| {
                    let head = matches!(p, Place::Section(..));
                    let field = matches!(p, Place::Field(_) | Place::Element(_));
                    // From no row the arrows start at the first or last field;
                    // a head is reached by moving through it, as Tab skips them.
                    let fields_only = !sections && (tab || from.is_none());
                    (!sections || head) && (!fields_only || field)
                        && from.is_none_or(|n| if back { *i < n } else { *i > n })
                });
                let next = if back { candidates.next_back() } else { candidates.next() };
                self.key = None;
                if let Some((_, place)) = next {
                    self.column = None;
                    self.here = Some(place.clone());
                    self.moved = true;
                    // Tab back goes to the last number of the row above.
                    self.part = if k == "previous" { usize::MAX } else { 0 };
                    if tab {
                        self.key = Some("tab_edit");
                    }
                }
            }
            _ => {}
        }
        if self.here.is_some() {
            self.marked = true;
        }
        self.order.clear();
        (self.parts, self.typing, self.opens) = ((0, 0), false, false);
    }

    /// The last part of the row being drawn.
    pub fn last_part(&self) -> usize {
        self.parts.1.saturating_sub(1)
    }

    /// The number of the row's run before or after the one typed in.
    fn typed_beside(&self, back: bool) -> Option<usize> {
        let to = if back { self.part.checked_sub(1) } else { self.part.checked_add(1) };
        to.filter(|n| *n < self.parts.0)
    }

    /// The row has `all` parts, and the first `typed` are typed in.
    fn fit(&mut self, (typed, all): (usize, usize)) {
        self.parts = (typed, all);
        if self.part >= all {
            self.part = typed.saturating_sub(1);
        }
    }

    pub fn visit(&mut self, place: Place) -> bool {
        if self.first_in_list && matches!(place, Place::Field(_) | Place::Element(_)) {
            self.first_in_list = false;
            self.choose(place.clone());
            self.key = Some("tab_edit");
            self.moved = true;
        }
        let here = self.here.as_ref() == Some(&place);
        self.order.push(place);
        here
    }

    pub(super) fn tab_into_list(&mut self) {
        self.first_in_list = true;
    }

    /// The cursor goes to `place` (a click, a jump, a focus): that row is
    /// current. A click's row shows no outline until a key moves.
    pub fn choose(&mut self, place: Place) {
        if self.here.as_ref() != Some(&place) {
            self.part = 0;
        }
        self.here = Some(place);
        self.column = None;
        self.stepped = None;
        self.editing = false;
        self.marked = true;
    }

    pub fn step(&mut self, doc: &super::TagDoc, tag: TagId, address: u32, bytes: &[u8]) {
        if self.editing && self.field(address) && matches!(self.key, Some("left" | "right" | "up" | "down" | "play")) {
            if let Some((_, _, latest)) = &mut self.stepped {
                *latest = bytes.to_vec();
            } else if let Some(before) = doc.read(tag, address, bytes.len() as u32) {
                self.stepped = Some((address, before, bytes.to_vec()));
            }
        }
    }

    pub fn finish(&mut self) {
        if let Some(old) = self.release.take() {
            // SAFETY: on the UI thread after the old input processed Tab.
            // Leave any newly activated input alone.
            unsafe {
                if dear_imgui_rs::sys::igGetActiveID() == old {
                    dear_imgui_rs::sys::igClearActiveID();
                }
            }
        }
        // The cursor's row left the form (its section folded, its element
        // closed): the form's first row takes it, its outline as it was.
        if self.here.as_ref().is_some_and(|p| !self.order.contains(p)) {
            self.here = self.order.first().cloned();
            self.editing = false;
        }
        self.key = None;
    }

    /// A key started an edit of the cursor's row.
    pub fn edit_by_keys(&mut self) {
        self.editing = true;
        self.by_pointer = false;
    }

    pub fn field(&self, address: u32) -> bool {
        self.here == Some(Place::Field(address))
    }

    pub fn element(&self, address: u32) -> bool {
        self.here == Some(Place::Element(address))
    }

    pub fn entering(&self, address: u32) -> bool {
        self.field(address) && self.part == 0 && matches!(self.key, Some("edit" | "tab_edit"))
    }
}

impl super::PanelState {
    #[cfg(test)]
    pub(crate) fn cursor_on(&self, address: u32) -> bool {
        self.cursor.field(address)
    }

    #[cfg(test)]
    pub(crate) fn editing_row(&self) -> bool {
        self.cursor.editing
    }

    /// Where the cursor is, for a test's message.
    #[cfg(test)]
    pub(crate) fn cursor_at(&self) -> String {
        format!("{:?}", self.cursor.here)
    }

    /// The part of its row the cursor is on, for a test.
    #[cfg(test)]
    pub(crate) fn cursor_part(&self) -> usize {
        self.cursor.part
    }

    /// Whether Command and Return open the tag the cursor's row names, not
    /// what the window does with them.
    pub fn opens_by_keys(&self) -> bool {
        self.cursor.opens
    }

    /// Whether a key has put the cursor on its row: its outline is on.
    pub fn cursor_by_keys(&self) -> bool {
        self.cursor.by_keys
    }

    /// A key of the page outside the rows (a jump) is about to name a row.
    pub fn cursor_from_keys(&mut self) {
        self.cursor.by_keys = true;
    }

    pub(super) fn begin_rows(&mut self, ui: &Ui, tag: TagId) {
        use dear_imgui_rs::MouseButton;
        let typing = ui.io().want_text_input();
        let blocked = self.block_keys || ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
            || (typing && !self.cursor.editing);
        let mut key = if blocked { None } else { keys::pressed(ui) }.filter(|k| {
            !typing || matches!(*k, "next" | "previous" | "edit" | "escape" | "up" | "down")
        });
        // A list title and its visible rows are one stop. Preserve the
        // cursor until the list has handled the key in this frame.
        if let Some(Place::Field(pair)) = self.cursor.here
            && let Some(picked) = self.picked.get(&(tag, pair))
            && !picked.all.is_empty()
        {
            key = match key {
                Some("up" | "down") => {
                    self.cursor.by_keys = true;
                    None
                }
                Some("next") => {
                    self.cursor.by_keys = true;
                    Some("list_tab")
                }
                other => other,
            };
        }
        // The flag box takes Return and Escape before the row can end the
        // edit. Its active search input handles these keys directly.
        if let Some(Place::Field(address)) = self.cursor.here
            && self.flag_tag == Some(tag)
            && let Some(flags) = self.flag_boxes.get(&address)
        {
            key = match key {
                Some("edit" | "escape" | "up" | "down") if flags.search_active() => None,
                Some("escape") if !typing && flags.is_open() => Some("flags_escape"),
                Some("edit") if flags.handles_return(self.cursor.editing) => Some("flags_return"),
                key => key,
            };
        }
        // A click takes the outline off the cursor's row, which stays the
        // cursor's, and ends the current row until the click names one.
        if [MouseButton::Left, MouseButton::Right].into_iter().any(|b| ui.is_mouse_clicked(b)) {
            self.cursor.by_keys = false;
            self.cursor.marked = false;
        }
        // Space toggles or plays the outlined row. With no row outlined the
        // pointer drives the page, and Space peeks the row under it
        // (`ui::tags`), as it does everywhere else.
        if key == Some("play") && !self.cursor.by_keys {
            key = None;
        }
        let io = ui.io();
        let opens = !blocked && !typing && self.cursor.opens && (io.key_super() || io.key_ctrl())
            && ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::Enter, false);
        self.cursor.begin(tag, key);
        if opens {
            self.cursor.key = Some("open");
        }
        if matches!(key, Some("next" | "previous")) {
            // SAFETY: the focused control belongs to this UI thread.
            let active = unsafe { dear_imgui_rs::sys::igGetActiveID() };
            self.cursor.release = (active != 0).then_some(active);
        }
        if key == Some("escape") && self.cursor.here.is_none() {
            if let Some(field) = crate::ui::interact::picked_field().filter(|f| f.tag == tag) {
                crate::ui::interact::moved_field(tag, &field.path, None);
            }
            self.selected = None;
            self.bytes = None;
        }
        // A current row's help is written by the row as it draws. Until one
        // is current, the line says how the keys drive the rows.
        self.help_line = if self.cursor.marked { String::new() } else { keys::hint() };
    }
}

impl Cx<'_, '_> {
    pub(super) fn row_key(&self, r: &Row, id: &str) -> bool {
        self.form && self.st.cursor.field(r.address) && self.st.cursor.key == Some(id)
    }

    /// The tag the reference in row `r` names, when it opens.
    fn named(&self, r: &Row) -> Option<u32> {
        let bytes = self.doc.read(self.tag, r.address, r.field.kind.width())?;
        super::reference::datum(&r.field.kind, &bytes).filter(|id| super::reference::buttons(self.doc, None, *id).open.is_none())
    }

    /// How many parts of the row are typed in or pick its value, and how
    /// many it has with its buttons: a colour's strength and alpha, a
    /// reference's Open and Clear, a string ID's Open, an unnamed value's
    /// Show as, then Steer in 3D or the button of its picture.
    fn parts(&self, layout: &Layout, r: &Row) -> (usize, usize) {
        let f = r.field;
        let (typed, more) = match f.kind {
            _ if super::colour::form(f).is_some() => (1, self.colour_numbers(r).len()),
            Kind::Float { count, .. } if self.chosen_view(f, count as usize).is_some() => (1, 0),
            Kind::Int { count, .. } | Kind::Float { count, .. } => (count.max(1) as usize, 0),
            Kind::TagRef { .. } | Kind::Datum { .. } => {
                let id = self.doc.read(self.tag, r.address, f.kind.width())
                    .and_then(|bytes| super::reference::datum(&f.kind, &bytes));
                let more = match id {
                    Some(u32::MAX) => 1,
                    Some(0) | None => 0,
                    Some(id) => 3 + usize::from(self.doc.tag(TagId(id))
                        .is_some_and(|t| matches!(&t.group.0, b"snd!" | b"lsnd"))),
                };
                (1, more)
            }
            Kind::StringId | Kind::Unknown { .. } => (1, 1),
            _ => (1, 0),
        };
        (typed, typed + more + usize::from(self.steers(r) || self.pictured(layout, r).is_some()))
    }

    /// The numbers a colour's row has after the colour itself.
    fn colour_numbers(&self, r: &Row) -> Vec<&'static str> {
        let Some(form) = super::colour::form(r.field) else { return Vec::new() };
        let bytes = self.doc.read(self.tag, r.address, r.field.kind.width());
        bytes.map_or_else(Vec::new, |b| super::colour::numbers(form, &b))
    }

    /// The button of the row that Return presses: its part.
    pub(super) fn part_pressed(&self, r: &Row) -> Option<usize> {
        if self.row_key(r, "open") {
            return Some(1);
        }
        let cursor = &self.st.cursor;
        (self.row_key(r, "edit") && cursor.part >= cursor.parts.0).then_some(cursor.part)
    }

    /// Part `n` has the ring over its actual box while the keys are on it.
    pub(super) fn part(&mut self, r: &Row, n: usize, area: Area) {
        if !self.form || !self.st.cursor.field(r.address) {
            return;
        }
        let cursor = &mut self.st.cursor;
        if n < cursor.parts.0 && self.ui.is_item_active() {
            cursor.typing = true;
            // The one a click is in is where the keys go on from.
            if !cursor.by_keys {
                cursor.part = n;
            }
        }
        if n > 0 && n == cursor.part && cursor.by_keys && !cursor.editing {
            let (min, max) = area.corners();
            crate::ui::kit::touch::finish(self.ui, &theme::paint(), min, max, true, false);
        }
    }

    pub(super) fn field_key(&mut self, layout: &Layout, r: &Row) {
        if !self.form || !self.st.cursor.field(r.address) {
            return;
        }
        let parts = self.parts(layout, r);
        self.st.cursor.fit(parts);
        let reference = matches!(r.field.kind, Kind::TagRef { .. } | Kind::Datum { .. });
        self.st.cursor.opens = reference && self.st.cursor.by_keys && self.named(r).is_some();
        let part = self.st.cursor.part;
        match self.st.cursor.key {
            Some("remove") if reference && r.read_only.is_none() => {
                if let Ok(Some(action)) = super::reference::clear_action(self.doc, self.tag, &r.path) {
                    self.actions.push(super::Action::Tag(action));
                    self.actions.push(super::Action::Tag(super::TagAction::Seal));
                }
            }
            // A colour's own numbers are typed; every other part past the
            // value is a button, which the part itself answers
            // ([`Cx::part_pressed`]).
            Some("edit" | "tab_edit") if part >= parts.0 => {
                let number = part.checked_sub(1).and_then(|n| self.colour_numbers(r).get(n).copied());
                if let Some(id) = number.filter(|_| r.read_only.is_none()) {
                    self.st.cursor.edit_by_keys();
                    crate::ui::kit::number::focus_number(self.ui, id);
                }
            }
            Some("cancel") => {
                if let Some((address, before, after)) = self.st.cursor.stepped.take()
                    && r.address == address && r.read_only.is_none()
                    && self.doc.read(self.tag, address, after.len() as u32).as_deref() == Some(after.as_slice())
                {
                    self.write(address, before, &r.field.name);
                    self.actions.push(super::Action::Tag(super::TagAction::Seal));
                }
            }
            Some("revert" | "revert_disc") => self.reset_row(r, self.row_key(r, "revert_disc")),
            Some("play") if matches!(r.field.kind, Kind::TagRef { .. } | Kind::Datum { .. }) => {
                if let Some(bytes) = self.doc.read(self.tag, r.address, r.field.kind.width())
                    && let Some(id) = super::reference::datum(&r.field.kind, &bytes)
                    && let Some(t) = self.doc.tag(TagId(id))
                    && matches!(&t.group.0, b"snd!" | b"lsnd")
                {
                    self.st.play_reference = Some(t.id);
                }
            }
            Some("edit" | "tab_edit") if matches!(r.field.kind, Kind::Flags { .. }) => {
                self.st.cursor.edit_by_keys();
            }
            Some("edit" | "tab_edit") if r.read_only.is_none() => {
                match &r.field.kind {
                    Kind::Block(_) | Kind::Data => {}
                    Kind::TagRef { .. } | Kind::Datum { .. } => {
                        if let Some(bytes) = self.doc.read(self.tag, r.address, r.field.kind.width())
                            && let Some(id) = super::reference::datum(&r.field.kind, &bytes)
                            && super::reference::buttons(self.doc, r.read_only, id).pick.is_none()
                        {
                            self.open_picker(r, picker::What::Reference);
                        }
                    }
                    // Its combo opens itself; one with no names, its number.
                    Kind::Enum { values, .. } => {
                        if !values.iter().any(|v| super::row::is_name(v)) && self.st.cursor.key == Some("edit") {
                            self.open_picker(r, picker::What::Number);
                        }
                    }
                    _ if super::colour::form(r.field).is_some() => {}
                    Kind::Text { .. } | Kind::StringId => {
                        self.st.cursor.edit_by_keys();
                        self.ui.set_keyboard_focus_here();
                    }
                    Kind::Float { count, .. } if self.chosen_view(r.field, *count as usize).is_some() => {
                        self.math_asked = Some(r.address);
                    }
                    Kind::Int { .. } | Kind::Float { .. } | Kind::Word | Kind::Unknown { .. } => {
                        self.st.cursor.edit_by_keys();
                        let id = match r.field.kind {
                            Kind::Int { .. } => format!("##v{part}"),
                            Kind::Float { .. } => format!("##v-{part}"),
                            _ => "##v".to_owned(),
                        };
                        crate::ui::kit::number::focus_number(self.ui, &id);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
