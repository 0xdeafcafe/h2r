//! The form owns the cursor. The order is rebuilt by the same walk that
//! draws the form, including section heads and the shown element of a list.
use super::{Cx, Row, keys, picker};
use crate::theme;
use dear_imgui_rs::Ui;
use map::TagId;
use tags::registry::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Section(u32, String),
    Field(u32),
    Element(u32),
}

/// The keys that act on the cursor's row. One of them brings its outline;
/// the shell's chords (Save, Undo, Find) leave the outline as it is.
const ROW_KEYS: &[&str] = &[
    "up", "down", "left", "right", "next", "previous", "section_up", "section_down", "escape", "edit",
    "menu", "play", "revert", "revert_disc", "add", "remove", "duplicate", "move_up", "move_down",
];

#[derive(Clone, Default, Debug)]
pub(super) struct Cursor {
    tag: Option<TagId>,
    order: Vec<Place>,
    pub here: Option<Place>,
    pub editing: bool,
    pub key: Option<&'static str>,
    pub moved: bool,
    pub bit: Option<u32>,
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
}

impl Cursor {
    pub fn begin(&mut self, tag: TagId, key: Option<&'static str>) {
        if self.tag != Some(tag) {
            *self = Self { tag: Some(tag), ..Self::default() };
        }
        self.moved = false;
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
                    // From no row the arrows start at the first or last field;
                    // a head is reached by moving through it, as Tab skips them.
                    let fields_only = !sections && (tab || from.is_none());
                    (!sections || head) && (!fields_only || !head)
                        && from.is_none_or(|n| if back { *i < n } else { *i > n })
                });
                let next = if back { candidates.next_back() } else { candidates.next() };
                self.key = None;
                if let Some((_, place)) = next {
                    self.column = None;
                    self.here = Some(place.clone());
                    self.moved = true;
                    self.bit = None;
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
    }

    pub fn visit(&mut self, place: Place) -> bool {
        let here = self.here.as_ref() == Some(&place);
        self.order.push(place);
        here
    }

    /// The cursor goes to `place` (a click, a jump, a focus): that row is
    /// current. A click's row shows no outline until a key moves.
    pub fn choose(&mut self, place: Place) {
        if self.here.as_ref() != Some(&place) {
            self.bit = None;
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
        self.field(address) && matches!(self.key, Some("edit" | "tab_edit"))
    }
}

pub(super) fn ring(ui: &Ui, [x, y]: [f32; 2], right: f32, bottom: f32) {
    ui.get_window_draw_list().add_rect([x + 0.5, y + 0.5], [right - 0.5, bottom - 0.5], theme::ACCENT)
        .rounding(theme::row_r()).thickness(1.0).build();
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
        // The Summary card and the rows take turns with Tab. Inside the
        // card it is the card's; off the card's last item it edits the
        // form's first row; with no row outlined and none in edit it enters
        // the card first. While the card holds it, the rows get no key.
        let tabbed = matches!(key, Some("next" | "previous"));
        self.summary.takes = false;
        match (key, self.summary.focus) {
            (_, Some(i)) if tabbed && i < self.summary.last => {
                self.summary.takes = true;
                key = None;
            }
            (Some("next"), Some(_)) => {
                self.summary.focus = None;
                self.cursor.here = None;
            }
            (_, Some(_)) => {
                self.summary.takes = tabbed;
                key = None;
            }
            (Some("next" | "previous"), None)
                if !self.cursor.by_keys && !self.cursor.editing && !self.summary.out =>
            {
                self.summary.takes = true;
                key = None;
            }
            _ => {}
        }
        self.cursor.begin(tag, key);
        // ⇧Tab off the rows' first field hands the keys back to the card.
        if key == Some("previous") && !self.cursor.moved && !self.summary.out {
            self.summary.enter_end = true;
            self.cursor.by_keys = false;
            self.cursor.marked = false;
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

    pub(super) fn field_key(&mut self, r: &Row) {
        if !self.form || !self.st.cursor.field(r.address) {
            return;
        }
        match self.st.cursor.key {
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
                    Kind::Flags { .. } => {
                        self.st.flag_open.insert((self.tag, r.address), true);
                        self.st.cursor.edit_by_keys();
                    }
                    Kind::Enum { values, .. } => {
                        let count = values.iter().filter(|v| super::row::is_name(v)).count();
                        if count == 0 {
                            self.open_picker(r, picker::What::Number);
                        } else if count > 4 {
                            // Activate the very combo the pointer opens, in this row's ID scope.
                            let id = self.ui.get_id("##enum-dropdown").raw();
                            // SAFETY: this is the current UI thread and a live ImGui context.
                            unsafe { dear_imgui_rs::sys::igActivateItemByID(id) };
                        } else {
                            self.st.cursor.edit_by_keys();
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
                            Kind::Int { .. } => "##v0",
                            Kind::Float { .. } => "##v-0",
                            _ => "##v",
                        };
                        theme::focus_number(self.ui, id);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
